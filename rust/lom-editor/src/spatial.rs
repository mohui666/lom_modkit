//! Packed bounding-volume tree for immutable graph layouts. A long return edge
//! occupies one entry, regardless of how many rows or columns it crosses.
use eframe::egui::Rect;

#[derive(Default)]
pub(crate) struct Index {
    items: Vec<(usize, Rect)>,
    nodes: Vec<Node>,
}
struct Node {
    bounds: Rect,
    contents: Contents,
}
enum Contents {
    Leaf(std::ops::Range<usize>),
    Branch { left: usize, right: usize },
}

impl Index {
    pub(crate) fn new(rects: impl IntoIterator<Item = Rect>) -> Self {
        let mut tree = Self {
            items: rects
                .into_iter()
                .enumerate()
                .filter(|(_, r)| r.is_finite() && !r.is_negative())
                .collect(),
            nodes: Vec::new(),
        };
        if !tree.items.is_empty() {
            tree.build(0, tree.items.len());
        }
        tree
    }

    fn build(&mut self, start: usize, end: usize) -> usize {
        let slice = &mut self.items[start..end];
        let bounds = slice.iter().fold(Rect::NOTHING, |b, (_, r)| b.union(*r));
        let index = self.nodes.len();
        self.nodes.push(Node {
            bounds,
            contents: Contents::Leaf(start..end),
        });
        if slice.len() > 12 {
            let mid = slice.len() / 2;
            let axis = usize::from(bounds.height() > bounds.width());
            slice.select_nth_unstable_by(mid, |a, b| {
                a.1.center()[axis].total_cmp(&b.1.center()[axis])
            });
            let left = self.build(start, start + mid);
            let right = self.build(start + mid, end);
            self.nodes[index].contents = Contents::Branch { left, right };
        }
        index
    }

    fn visit(&self, index: usize, area: Rect, hits: &mut Vec<usize>) {
        let node = &self.nodes[index];
        if !node.bounds.intersects(area) {
            return;
        }
        match &node.contents {
            Contents::Leaf(range) => hits.extend(
                self.items[range.clone()]
                    .iter()
                    .filter_map(|(id, r)| r.intersects(area).then_some(*id)),
            ),
            Contents::Branch { left, right } => {
                self.visit(*left, area, hits);
                self.visit(*right, area, hits);
            }
        }
    }

    /// Routing may touch an obstacle's border. A zero-width or zero-height
    /// segment crossing its interior must still count as an intersection.
    pub(crate) fn crosses_interior(&self, segment: Rect) -> bool {
        !self.nodes.is_empty() && self.crosses(0, segment)
    }

    fn crosses(&self, index: usize, segment: Rect) -> bool {
        let overlaps = |r: Rect| {
            segment.left() < r.right()
                && segment.right() > r.left()
                && segment.top() < r.bottom()
                && segment.bottom() > r.top()
        };
        let node = &self.nodes[index];
        if !overlaps(node.bounds) {
            return false;
        }
        match &node.contents {
            Contents::Leaf(range) => self.items[range.clone()].iter().any(|(_, r)| overlaps(*r)),
            Contents::Branch { left, right } => {
                self.crosses(*left, segment) || self.crosses(*right, segment)
            }
        }
    }

    pub(crate) fn query(&self, area: Rect) -> Vec<usize> {
        let mut hits = Vec::new();
        if !self.nodes.is_empty() {
            self.visit(0, area, &mut hits);
        }
        // Restore the original paint and hit-test order.
        hits.sort_unstable();
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{pos2, vec2};

    #[test]
    fn obstacles_allow_border_contacts_but_block_crossings() {
        let obstacles = Index::new(
            (0..64).map(|i| Rect::from_min_size(pos2(i as f32 * 10., 2.), vec2(6., 8.))),
        );
        for (y, expected) in [(2., false), (3., true), (10., false), (11., false)] {
            let segment = Rect::from_two_pos(pos2(0., y), pos2(600., y));
            assert_eq!(obstacles.crosses_interior(segment), expected);
        }
        for (x, expected) in [(0., false), (1., true), (606., false), (635., true)] {
            let segment = Rect::from_two_pos(pos2(x, 0.), pos2(x, 12.));
            assert_eq!(obstacles.crosses_interior(segment), expected);
        }
    }

    #[test]
    fn queries_match_linear_scan_including_boundary_hits_and_long_links() {
        let mut data = vec![
            Rect::NOTHING,
            Rect::from_min_max(pos2(-10., -1e6), pos2(-10., 1e6)),
        ];
        data.extend((0..5000).map(|i| {
            Rect::from_min_size(
                pos2(
                    ((i * 331) % 101) as f32 * 27.,
                    ((i * 131) % 53) as f32 * 144.,
                ),
                vec2(40., 73.),
            )
        }));
        let tree = Index::new(data.iter().copied());
        for i in -5..100 {
            let area = Rect::from_min_size(pos2(i as f32 * 10., i as f32 * 30.), vec2(560., 410.));
            let expected = data
                .iter()
                .enumerate()
                .filter_map(|(i, r)| area.intersects(*r).then_some(i))
                .collect::<Vec<_>>();
            assert_eq!(tree.query(area), expected);
        }
        assert!(Index::default().query(Rect::EVERYTHING).is_empty());
    }
}
