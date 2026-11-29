//! The split tree of one workspace. Leaves are pane ids, it knows nothing about terminals.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x as f64 && y >= self.y as f64 && x < (self.x + self.w) as f64 && y < (self.y + self.h) as f64
    }
}

pub enum Node {
    Leaf(usize),
    /// `down` stacks a over b, otherwise a sits left of b. `ratio` is a's share.
    Split { down: bool, ratio: f32, a: Box<Node>, b: Box<Node> },
}

impl Node {
    pub fn contains(&self, id: usize) -> bool {
        match self {
            Node::Leaf(i) => *i == id,
            Node::Split { a, b, .. } => a.contains(id) || b.contains(id),
        }
    }

    pub fn ids(&self, out: &mut Vec<usize>) {
        match self {
            Node::Leaf(i) => out.push(*i),
            Node::Split { a, b, .. } => {
                a.ids(out);
                b.ids(out);
            }
        }
    }

    /// Puts `new` beside `target`, right of it or below it.
    pub fn split(&mut self, target: usize, new: usize, down: bool) -> bool {
        match self {
            Node::Leaf(i) if *i == target => {
                *self = Node::Split { down, ratio: 0.5, a: Box::new(Node::Leaf(target)), b: Box::new(Node::Leaf(new)) };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => a.split(target, new, down) || b.split(target, new, down),
        }
    }

    /// Takes `target` out, its sibling gets the space. A tree that is only `target` can't remove it.
    pub fn remove(&mut self, target: usize) -> bool {
        let Node::Split { a, b, .. } = self else { return false };
        let keep = if matches!(**a, Node::Leaf(i) if i == target) {
            std::mem::replace(&mut **b, Node::Leaf(0))
        } else if matches!(**b, Node::Leaf(i) if i == target) {
            std::mem::replace(&mut **a, Node::Leaf(0))
        } else {
            return a.remove(target) || b.remove(target);
        };
        *self = keep;
        true
    }

    /// Moves the nearest divider of that orientation around `target` by `delta` of its parent's size.
    pub fn resize(&mut self, target: usize, down: bool, delta: f32) -> bool {
        let Node::Split { down: d, ratio, a, b } = self else { return false };
        if a.resize(target, down, delta) || b.resize(target, down, delta) {
            return true;
        }
        if *d == down && (a.contains(target) || b.contains(target)) {
            *ratio = (*ratio + delta).clamp(0.1, 0.9);
            return true;
        }
        false
    }

    /// Each pane's rectangle inside `r`, with `gap` pixels between panes for the divider.
    pub fn rects(&self, r: Rect, gap: i32, out: &mut Vec<(usize, Rect)>) {
        match self {
            Node::Leaf(i) => out.push((*i, r)),
            Node::Split { down: true, ratio, a, b } => {
                let h = ((r.h - gap) as f32 * ratio) as i32;
                a.rects(Rect { h, ..r }, gap, out);
                b.rects(Rect { y: r.y + h + gap, h: r.h - h - gap, ..r }, gap, out);
            }
            Node::Split { down: false, ratio, a, b } => {
                let w = ((r.w - gap) as f32 * ratio) as i32;
                a.rects(Rect { w, ..r }, gap, out);
                b.rects(Rect { x: r.x + w + gap, w: r.w - w - gap, ..r }, gap, out);
            }
        }
    }
}

/// The pane next to `from` in direction (dx, dy), the closest one that overlaps it on the other axis.
pub fn neighbor(rects: &[(usize, Rect)], from: usize, dx: i32, dy: i32) -> Option<usize> {
    let f = rects.iter().find(|(i, _)| *i == from)?.1;
    let beyond = |r: &Rect| match (dx.signum(), dy.signum()) {
        (1, _) => r.x >= f.x + f.w,
        (-1, _) => r.x + r.w <= f.x,
        (_, 1) => r.y >= f.y + f.h,
        _ => r.y + r.h <= f.y,
    };
    let overlaps = |r: &Rect| if dx != 0 { r.y < f.y + f.h && r.y + r.h > f.y } else { r.x < f.x + f.w && r.x + r.w > f.x };
    let (cx, cy) = (f.x + f.w / 2, f.y + f.h / 2);
    rects
        .iter()
        .filter(|(i, r)| *i != from && beyond(r) && overlaps(r))
        .min_by_key(|(_, r)| (r.x + r.w / 2 - cx).abs() + (r.y + r.h / 2 - cy).abs())
        .map(|(i, _)| *i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects(n: &Node) -> Vec<(usize, Rect)> {
        let mut out = Vec::new();
        n.rects(Rect { x: 0, y: 0, w: 101, h: 51 }, 1, &mut out);
        out
    }

    #[test]
    fn split_focus_resize_remove() {
        let mut t = Node::Leaf(1);
        assert!(t.split(1, 2, false)); // 1 | 2
        assert!(t.split(2, 3, true)); // 1 | 2 over 3
        let r = rects(&t);
        assert_eq!(r[0], (1, Rect { x: 0, y: 0, w: 50, h: 51 }));
        assert_eq!(r[1], (2, Rect { x: 51, y: 0, w: 50, h: 25 }));
        assert_eq!(r[2], (3, Rect { x: 51, y: 26, w: 50, h: 25 }));
        assert_eq!(neighbor(&r, 1, 1, 0), Some(2));
        assert_eq!(neighbor(&r, 2, 0, 1), Some(3));
        assert_eq!(neighbor(&r, 3, -1, 0), Some(1));
        assert_eq!(neighbor(&r, 1, -1, 0), None);
        assert!(t.resize(3, false, 0.2)); // the side by side divider moves right
        assert_eq!(rects(&t)[0].1.w, 70);
        assert!(!t.resize(1, true, 0.1)); // 1 has no divider above or below it
        assert!(t.remove(2));
        let mut ids = Vec::new();
        t.ids(&mut ids);
        assert_eq!(ids, [1, 3]);
        assert!(t.remove(3));
        assert!(matches!(t, Node::Leaf(1)));
        assert!(!t.remove(1));
    }
}
