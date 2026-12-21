//! Bounded visibility search on obstacle coordinates. Exact copper/board checks
//! belong to the caller; a graph edge is accepted only after that check passes.
use crate::{Router, Style};
use pcb_ir::Point;
use std::{cmp::Reverse, collections::BinaryHeap};

pub type Bounds = [i64; 4];
const MAX_AXIS: usize = 100;
const MAX_EXPANSIONS: usize = 12_000;

fn cost(a: Point, b: Point, style: Style) -> u128 {
    let dx = (i128::from(a.x.raw()) - i128::from(b.x.raw())).unsigned_abs();
    let dy = (i128::from(a.y.raw()) - i128::from(b.y.raw())).unsigned_abs();
    match style {
        Style::Orthogonal => (dx + dy) * 1000,
        Style::FortyFive => dx.max(dy) * 1000 + dx.min(dy) * 414,
    }
}
fn direction(a: Point, b: Point) -> (i128, i128) {
    (
        (i128::from(b.x.raw()) - i128::from(a.x.raw())).signum(),
        (i128::from(b.y.raw()) - i128::from(a.y.raw())).signum(),
    )
}
fn simplify(points: Vec<Point>) -> Vec<Point> {
    let mut result = Vec::new();
    for point in points {
        if result.last() == Some(&point) {
            continue;
        }
        if result.len() >= 2
            && direction(result[result.len() - 2], result[result.len() - 1])
                == direction(result[result.len() - 1], point)
        {
            result.pop();
        }
        result.push(point);
    }
    result
}

/// Search legal orthogonal/45-degree paths through a compressed coordinate grid.
/// Budget exhaustion is a clean failure, never permission to skip validation.
pub fn search(
    start: Point,
    end: Point,
    style: Style,
    obstacles: &[Bounds],
    legal: impl FnMut(&[Point]) -> bool,
) -> Option<Vec<Point>> {
    let mut remaining = usize::MAX;
    search_with_budget(start, end, style, obstacles, &mut remaining, legal)
}

/// Charge each candidate edge against a shared allowance across detours.
/// The final simplified path must still pass validation in its entirety.
pub fn search_with_budget(
    start: Point,
    end: Point,
    style: Style,
    obstacles: &[Bounds],
    remaining: &mut usize,
    mut legal: impl FnMut(&[Point]) -> bool,
) -> Option<Vec<Point>> {
    search_with_penalty(start, end, style, obstacles, remaining, |path| {
        legal(path).then_some(0)
    })
}

/// Like [`search_with_budget`], with a non-negative surcharge on each legal
/// graph edge (1,000 units per nm). Return `None` for forbidden edges. The
/// distance heuristic deliberately omits the surcharge and remains admissible.
pub fn search_with_penalty(
    start: Point,
    end: Point,
    style: Style,
    obstacles: &[Bounds],
    remaining: &mut usize,
    mut penalty: impl FnMut(&[Point]) -> Option<u128>,
) -> Option<Vec<Point>> {
    let mut xs = vec![start.x.raw(), end.x.raw()];
    let mut ys = vec![start.y.raw(), end.y.raw()];
    for &[left, bottom, right, top] in obstacles {
        xs.extend([left, right]);
        ys.extend([bottom, top]);
    }
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();
    if xs.len() > MAX_AXIS || ys.len() > MAX_AXIS {
        return None;
    }
    let index = |p: Point| -> Option<usize> {
        Some(ys.binary_search(&p.y.raw()).ok()? * xs.len() + xs.binary_search(&p.x.raw()).ok()?)
    };
    let point = |i: usize| Point::new(xs[i % xs.len()], ys[i / xs.len()]);
    let first = index(start)?;
    let last = index(end)?;
    let size = xs.len() * ys.len();
    let mut distances = vec![u128::MAX; size];
    let mut parents: Vec<Option<(usize, Vec<Point>)>> = vec![None; size];
    let mut queue = BinaryHeap::new();
    distances[first] = 0;
    queue.push(Reverse((cost(start, end, style), 0_u128, first)));
    let mut expansions = 0;
    while let Some(Reverse((_, distance, node))) = queue.pop() {
        if distance != distances[node] {
            continue;
        }
        if node == last {
            let mut pieces = Vec::new();
            let mut cursor = last;
            while cursor != first {
                let (parent, path) = parents[cursor].as_ref()?;
                pieces.push(path.clone());
                cursor = *parent;
            }
            let mut path = vec![start];
            for piece in pieces.into_iter().rev() {
                path.extend(piece.into_iter().skip(1));
            }
            let path = simplify(path);
            return penalty(&path).map(|_| path);
        }
        expansions += 1;
        if expansions > MAX_EXPANSIONS {
            return None;
        }
        let x = node % xs.len();
        let y = node / xs.len();
        for (dx, dy) in [
            (-1, 0),
            (0, -1),
            (0, 1),
            (1, 0),
            (-1, -1),
            (-1, 1),
            (1, -1),
            (1, 1),
        ] {
            if style == Style::Orthogonal && dx != 0 && dy != 0 {
                continue;
            }
            let Some(nx) = x.checked_add_signed(dx).filter(|&n| n < xs.len()) else {
                continue;
            };
            let Some(ny) = y.checked_add_signed(dy).filter(|&n| n < ys.len()) else {
                continue;
            };
            let neighbor = ny * xs.len() + nx;
            let to = point(neighbor);
            let next_distance = distance.saturating_add(cost(point(node), to, style));
            if next_distance >= distances[neighbor] {
                continue;
            }
            for candidate in Router::candidates(point(node), to, style) {
                *remaining = remaining.checked_sub(1)?;
                if let Some(extra) = penalty(&candidate) {
                    let total = next_distance.saturating_add(extra);
                    if total < distances[neighbor] {
                        distances[neighbor] = total;
                        parents[neighbor] = Some((node, candidate));
                        queue.push(Reverse((
                            total.saturating_add(cost(to, end, style)),
                            total,
                            neighbor,
                        )));
                    }
                    if extra == 0 {
                        break;
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paid_edges_remain_legal_but_can_lose_to_a_short_detour() {
        let a = Point::new(0, 0);
        let b = Point::new(10, 0);
        let solve = |charge| {
            search_with_penalty(a, b, Style::Orthogonal, &[[3, -2, 7, 2]], &mut 128, |p| {
                let crosses = p.windows(2).any(|e| {
                    e[0].y.raw() == 0 && e[1].y.raw() == 0 && e[0].x.raw() <= 3 && e[1].x.raw() >= 7
                });
                Some(if crosses { charge } else { 0 })
            })
            .unwrap()
        };
        assert_eq!(solve(1_000), vec![a, b]);
        assert!(solve(9_000).iter().any(|p| p.y.raw() != 0));
    }

    #[test]
    fn detours_share_the_edge_budget_and_validate_the_final_path() {
        let mut remaining = 1;
        let mut calls = 0;
        for _ in 0..2 {
            let path = search_with_budget(
                Point::new(0, 0),
                Point::new(10, 0),
                Style::Orthogonal,
                &[],
                &mut remaining,
                |_| {
                    calls += 1;
                    calls == 1
                },
            );
            assert!(path.is_none());
        }
        assert_eq!(calls, 2);
        assert_eq!(remaining, 0);
    }

    #[test]
    fn search_routes_more_than_one_elbow_and_respects_the_leg_validator() {
        let bounds = [[3, -2, 7, 2]];
        for style in [Style::Orthogonal, Style::FortyFive] {
            let path = search(Point::new(0, 0), Point::new(10, 0), style, &bounds, |p| {
                p.windows(2).all(|w| {
                    let (a, b) = (w[0], w[1]);
                    // The expanded box edges are legal; its interior is blocked.
                    a.y.raw().min(b.y.raw()) >= 2
                        || a.y.raw().max(b.y.raw()) <= -2
                        || a.x.raw().min(b.x.raw()) >= 7
                        || a.x.raw().max(b.x.raw()) <= 3
                })
            })
            .unwrap();
            assert!(path.len() >= 4);
            assert_eq!(path.first(), Some(&Point::new(0, 0)));
            assert_eq!(path.last(), Some(&Point::new(10, 0)));
        }
        assert!(
            search(
                Point::new(0, 0),
                Point::new(10, 0),
                Style::Orthogonal,
                &bounds,
                |_| false
            )
            .is_none()
        );
    }

    #[test]
    fn extreme_coordinates_and_search_budgets_fail_without_overflow() {
        let path = search(
            Point::new(i64::MIN, i64::MIN),
            Point::new(i64::MAX, i64::MAX),
            Style::FortyFive,
            &[],
            |_| true,
        )
        .unwrap();
        assert_eq!(path.len(), 2);
        let dense: Vec<_> = (0..100).map(|i| [i, i, i + 200, i + 200]).collect();
        assert!(
            search(
                Point::new(0, 0),
                Point::new(10, 0),
                Style::Orthogonal,
                &dense,
                |_| true
            )
            .is_none()
        );
    }
}
