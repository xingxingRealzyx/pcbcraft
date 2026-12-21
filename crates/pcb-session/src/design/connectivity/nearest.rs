//! Exact closest anchor pairs for Prim's algorithm. Build each island index
//! once, then query its larger partner with the smaller set of unique points.
use super::{Node, Point};

// An absolute difference of two i64 values fits in u64. Each square fits
// in u128 and their sum in 129 bits. A carry bit preserves the exact order.
type Distance = (bool, u128);
fn squared(a: i64, b: i64) -> u128 {
    let diff = u128::from(a.abs_diff(b));
    diff * diff
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Connection {
    distance: Distance,
    pub(super) from: usize,
    pub(super) to: usize,
    pub(super) a: Point,
    pub(super) b: Point,
}
impl Connection {
    pub(super) fn key(&self) -> (Distance, usize, usize, Point, Point) {
        (self.distance, self.from, self.to, self.a, self.b)
    }
}
#[derive(Clone, Copy)]
struct Anchor {
    node: usize,
    point: Point,
}

pub(super) struct Index(Vec<Anchor>);
impl Index {
    pub(super) fn new(nodes: &[Node], group: &[usize]) -> Self {
        let mut anchors: Vec<_> = group
            .iter()
            .flat_map(|&node| {
                nodes[node]
                    .anchors
                    .iter()
                    .map(move |&point| Anchor { node, point })
            })
            .collect();
        // For equal distances the stable tiebreak prefers the lowest node.
        anchors.sort_unstable_by_key(|a| (a.point, a.node));
        anchors.dedup_by_key(|a| a.point);
        partition(&mut anchors, 0);
        Self(anchors)
    }
    pub(super) fn nearest(&self, other: &Self) -> Connection {
        let reverse = self.0.len() > other.0.len();
        let (points, target) = if reverse {
            (other, self)
        } else {
            (self, other)
        };
        let mut best = None;
        for &anchor in &points.0 {
            search(&target.0, 0, anchor, reverse, &mut best);
        }
        best.expect("each copper island has an anchor")
    }
}

fn partition(points: &mut [Anchor], axis: usize) {
    if points.len() < 2 {
        return;
    }
    let (left, _, right) = points.select_nth_unstable_by_key(points.len() / 2, |p| p.point[axis]);
    partition(left, 1 - axis);
    partition(right, 1 - axis);
}

fn search(
    points: &[Anchor],
    axis: usize,
    target: Anchor,
    reverse: bool,
    best: &mut Option<Connection>,
) {
    if points.is_empty() {
        return;
    }
    let at = points.len() / 2;
    let pivot = points[at];
    let (from, to) = if reverse {
        (pivot, target)
    } else {
        (target, pivot)
    };
    let (a, b) = (from.point, to.point);
    let (low, high) = squared(a[0], b[0]).overflowing_add(squared(a[1], b[1]));
    let candidate = Connection {
        distance: (high, low),
        from: from.node,
        to: to.node,
        a,
        b,
    };
    if best
        .as_ref()
        .is_none_or(|prior| candidate.key() < prior.key())
    {
        *best = Some(candidate);
    }
    if points.len() == 1 {
        return;
    }
    let (left, right) = (&points[..at], &points[at + 1..]);
    let (near, far) = if target.point[axis] < pivot.point[axis] {
        (left, right)
    } else {
        (right, left)
    };
    search(near, 1 - axis, target, reverse, best);
    // The far side can still win a tie on object identity or coordinates.
    if (false, squared(a[axis], b[axis])) <= best.as_ref().unwrap().distance {
        search(far, 1 - axis, target, reverse, best);
    }
}
