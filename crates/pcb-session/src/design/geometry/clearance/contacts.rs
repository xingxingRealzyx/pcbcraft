//! Intersect only distinct, initially disconnected components. A triangulated
//! zone often contains tens of thousands of faces already joined at shared
//! vertices. Each component gets a bounding volume tree; finding a single
//! exact witness between a pair is sufficient to join the whole components.
use super::{ContactShape, Copper, component_root};

#[derive(Clone, Copy)]
struct Bounds {
    left: i128,
    right: i128,
    bottom: i128,
    top: i128,
}
impl Bounds {
    fn of(copper: &Copper<'_>) -> Self {
        Self {
            left: copper.left,
            right: copper.right,
            bottom: copper.bottom,
            top: copper.top,
        }
    }
    fn extend(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            right: self.right.max(other.right),
            bottom: self.bottom.min(other.bottom),
            top: self.top.max(other.top),
        }
    }
    fn overlaps(self, other: Self) -> bool {
        self.left <= other.right
            && other.left <= self.right
            && self.bottom <= other.top
            && other.bottom <= self.top
    }
}

enum Items<'a, 'doc> {
    Leaf(&'a [ContactShape<'doc>]),
    Split(Box<[Tree<'a, 'doc>; 2]>),
}
struct Tree<'a, 'doc> {
    bounds: Bounds,
    count: usize,
    first: usize,
    single_layer: Option<&'doc str>,
    items: Items<'a, 'doc>,
}
impl<'a, 'doc> Tree<'a, 'doc> {
    fn new(items: &'a mut [ContactShape<'doc>]) -> Self {
        let count = items.len();
        let first = items[0].index;
        let bounds = items
            .iter()
            .map(|item| Bounds::of(&item.copper))
            .reduce(Bounds::extend)
            .expect("nonempty component");
        let (items, single_layer) = if count <= 8 {
            let layers = items[0].copper.layers.as_deref();
            let common = match layers {
                Some([only]) if items.iter().all(|i| i.copper.layers.as_deref() == layers) => {
                    Some(*only)
                }
                _ => None,
            };
            (Items::Leaf(items), common)
        } else {
            let horizontal = bounds.right - bounds.left >= bounds.top - bounds.bottom;
            let mid = count / 2;
            items.select_nth_unstable_by_key(mid, |item| {
                let shape = &item.copper;
                if horizontal {
                    shape.left + shape.right
                } else {
                    shape.bottom + shape.top
                }
            });
            let (left, right) = items.split_at_mut(mid);
            let children = Box::new([Self::new(left), Self::new(right)]);
            let common = children[0]
                .single_layer
                .filter(|l| Some(*l) == children[1].single_layer);
            (Items::Split(children), common)
        };
        Self {
            bounds,
            count,
            first,
            single_layer,
            items,
        }
    }
    fn touches(&self, other: &Self) -> bool {
        if !self.bounds.overlaps(other.bounds)
            || matches!((self.single_layer,other.single_layer),(Some(a),Some(b)) if a!=b)
        {
            return false;
        }
        if self.count < other.count {
            return other.touches(self);
        }
        match (&self.items, &other.items) {
            (Items::Split(children), _) => children.iter().any(|child| child.touches(other)),
            (_, Items::Split(children)) => children.iter().any(|child| self.touches(child)),
            (Items::Leaf(left), Items::Leaf(right)) => left.iter().any(|a| {
                right.iter().any(|b| {
                    Bounds::of(&a.copper).overlaps(Bounds::of(&b.copper))
                        && a.copper.shares_layer(&b.copper)
                        && a.touches(b)
                })
            }),
        }
    }
}
pub(super) fn join(
    shapes: &mut [ContactShape<'_>],
    parents: &mut [usize],
    contacts: &mut Vec<(usize, usize)>,
) {
    for at in 0..parents.len() {
        parents[at] = component_root(parents, at);
    }
    shapes.sort_unstable_by(|a, b| {
        a.copper
            .net
            .cmp(b.copper.net)
            .then_with(|| parents[a.index].cmp(&parents[b.index]))
    });
    for network in shapes.chunk_by_mut(|a, b| a.copper.net == b.copper.net) {
        if parents[network[0].index] == parents[network[network.len() - 1].index] {
            continue;
        }
        let mut groups: Vec<_> = network
            .chunk_by_mut(|a, b| parents[a.index] == parents[b.index])
            .map(Tree::new)
            .collect();
        groups.sort_unstable_by_key(|tree| tree.bounds.left);
        for (at, a) in groups.iter().enumerate() {
            for b in &groups[at + 1..] {
                if b.bounds.left > a.bounds.right {
                    break;
                }
                let left = component_root(parents, a.first);
                let right = component_root(parents, b.first);
                if left != right && a.touches(b) {
                    contacts.push((left, right));
                    parents[right] = left;
                }
            }
        }
    }
}
