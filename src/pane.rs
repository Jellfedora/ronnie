//! Split layout of a tab: a binary tree whose leaves are pane ids.


pub type PaneId = u64;

/// Width of the grab area between two panes (the visible line is 1px).
pub const DIVIDER_GRAB: f32 = 6.0;
/// Panes stop short of the divider so its grab area never overlaps a terminal.
pub const HALF_GRAB: f32 = DIVIDER_GRAB / 2.0;
pub const MIN_RATIO: f32 = 0.1;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    /// Children side by side.
    Horizontal,
    /// Children stacked.
    Vertical,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Debug)]
pub enum Node {
    Leaf(PaneId),
    Split { axis: Axis, ratio: f32, a: Box<Node>, b: Box<Node> },
}

impl Node {
    /// Replaces the leaf `target` by a split holding it and `new`, placed on the `side` of it.
    pub fn split(&mut self, target: PaneId, new: PaneId, side: Direction) -> bool {
        match self {
            Node::Leaf(id) if *id == target => {
                let axis = match side {
                    Direction::Left | Direction::Right => Axis::Horizontal,
                    Direction::Up | Direction::Down => Axis::Vertical,
                };
                let (old, new) = (Box::new(Node::Leaf(target)), Box::new(Node::Leaf(new)));
                let (a, b) = if matches!(side, Direction::Left | Direction::Up) { (new, old) } else { (old, new) };
                *self = Node::Split { axis, ratio: 0.5, a, b };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => a.split(target, new, side) || b.split(target, new, side),
        }
    }

    /// Removes a leaf; its sibling takes the parent's place. Returns false if `target` is the only leaf.
    pub fn remove(&mut self, target: PaneId) -> bool {
        let Node::Split { a, b, .. } = self else { return false };
        let keep = if matches!(**a, Node::Leaf(id) if id == target) {
            b
        } else if matches!(**b, Node::Leaf(id) if id == target) {
            a
        } else {
            return a.remove(target) || b.remove(target);
        };
        let keep = std::mem::replace(&mut **keep, Node::Leaf(0));
        *self = keep;
        true
    }

    /// Moves leaf `pane` to the `side` of leaf `target` (None: of the whole layout), sharing that place
    /// half and half. False if it can't (the only pane, or onto itself).
    pub fn move_to(&mut self, pane: PaneId, target: Option<PaneId>, side: Direction) -> bool {
        if target == Some(pane) || !self.remove(pane) {
            return false;
        }
        match target {
            Some(target) => self.split(target, pane, side),
            None => {
                // Around the whole layout: the pane on one side, everything else on the other.
                let axis = if matches!(side, Direction::Left | Direction::Right) { Axis::Horizontal } else { Axis::Vertical };
                let (old, new) = (Box::new(std::mem::replace(self, Node::Leaf(0))), Box::new(Node::Leaf(pane)));
                let (a, b) = if matches!(side, Direction::Left | Direction::Up) { (new, old) } else { (old, new) };
                *self = Node::Split { axis, ratio: 0.5, a, b };
                true
            }
        }
    }

    /// Swaps the places of two leaves (each keeps its program; the layout stays).
    pub fn swap(&mut self, x: PaneId, y: PaneId) {
        match self {
            Node::Leaf(id) if *id == x => *id = y,
            Node::Leaf(id) if *id == y => *id = x,
            Node::Leaf(_) => {}
            Node::Split { a, b, .. } => {
                a.swap(x, y);
                b.swap(x, y);
            }
        }
    }

    /// Pane ids in layout order (left/top first).
    pub fn leaves(&self) -> Vec<PaneId> {
        match self {
            Node::Leaf(id) => vec![*id],
            Node::Split { a, b, .. } => {
                let mut v = a.leaves();
                v.extend(b.leaves());
                v
            }
        }
    }

    pub fn first_leaf(&self) -> PaneId {
        match self {
            Node::Leaf(id) => *id,
            Node::Split { a, .. } => a.first_leaf(),
        }
    }
}

/// The pane closest to `from` in `dir`, among panes overlapping it on the other axis.
pub fn neighbor<R: Edges>(rects: &[(PaneId, R)], from: PaneId, dir: Direction) -> Option<PaneId> {
    let (_, src) = rects.iter().find(|(id, _)| *id == from)?;
    let src = src.edges();
    rects
        .iter()
        .filter(|(id, _)| *id != from)
        .filter_map(|(id, r)| {
            let r = r.edges();
            let (gap, overlap) = match dir {
                Direction::Left => (src.left - r.right, overlap((src.top, src.bottom), (r.top, r.bottom))),
                Direction::Right => (r.left - src.right, overlap((src.top, src.bottom), (r.top, r.bottom))),
                Direction::Up => (src.top - r.bottom, overlap((src.left, src.right), (r.left, r.right))),
                Direction::Down => (r.top - src.bottom, overlap((src.left, src.right), (r.left, r.right))),
            };
            (gap > -2.0 && overlap > 0.0).then_some((*id, gap, overlap))
        })
        // Nearest first, then the one sharing the most edge.
        .min_by(|x, y| x.1.total_cmp(&y.1).then(y.2.total_cmp(&x.2)))
        .map(|(id, ..)| id)
}

/// How much two spans (start, end) overlap; negative when apart.
fn overlap(a: (f32, f32), b: (f32, f32)) -> f32 {
    a.1.min(b.1) - a.0.max(b.0)
}

/// A pane's place on screen, whatever the toolkit's own rectangle.
#[derive(Clone, Copy, Debug)]
pub struct Sides {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

pub trait Edges {
    fn edges(&self) -> Sides;
}

impl Edges for Sides {
    fn edges(&self) -> Sides {
        *self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_two_panes() {
        let mut n = Node::Leaf(1);
        n.split(1, 2, Direction::Right);
        n.split(2, 3, Direction::Down);
        assert_eq!(n.leaves(), [1, 2, 3]);
        n.swap(1, 3);
        assert_eq!(n.leaves(), [3, 2, 1]);
    }

    #[test]
    fn moves_a_pane_beside_another() {
        // 1 | (2 over 3): 3 moved left of 1, then 2 below everything.
        let mut n = Node::Leaf(1);
        n.split(1, 2, Direction::Right);
        n.split(2, 3, Direction::Down);
        assert!(n.move_to(3, Some(1), Direction::Left));
        assert_eq!(n.leaves(), [3, 1, 2]);
        assert!(n.move_to(2, None, Direction::Down));
        assert_eq!(n.leaves(), [3, 1, 2]);
        assert!(matches!(&n, Node::Split { axis: Axis::Vertical, b, .. } if matches!(**b, Node::Leaf(2))));
        // Not onto itself, nor the only pane.
        assert!(!n.move_to(2, Some(2), Direction::Up));
        let mut one = Node::Leaf(1);
        assert!(!one.move_to(1, None, Direction::Up));
    }
}
