//! The folding outline of the tree. Nodes are in preorder, so a folded node's
//! descendants are a contiguous range skipped in one step: no flattened copy.

use std::collections::HashSet;

use afpeek_core::{NodeId, Tree, registry::SfCategory};

/// Folded until opened: their content is already in the record list.
const FOLDED_BY_DEFAULT: &[SfCategory] = &[
    SfCategory(0xAF), // Page
    SfCategory(0xCE), // Resource
];

#[derive(Debug, Default)]
pub struct TreeView {
    /// Nodes whose folding differs from the default.
    toggled: HashSet<NodeId>,
    selected: Option<NodeId>,
    /// First row shown.
    top: NodeId,
}

impl TreeView {
    pub fn selected(&self) -> Option<NodeId> {
        self.selected
    }

    pub fn is_folded(&self, tree: &Tree, id: NodeId) -> bool {
        let default = FOLDED_BY_DEFAULT.contains(&SfCategory::of(tree.node(id).id));
        tree.has_children(id) && default != self.toggled.contains(&id)
    }

    pub fn toggle(&mut self, tree: &Tree, id: NodeId) {
        if tree.has_children(id) && !self.toggled.remove(&id) {
            self.toggled.insert(id);
        }
    }

    /// `id`, or its outermost folded ancestor.
    pub fn visible(&self, tree: &Tree, id: NodeId) -> NodeId {
        tree.ancestors(id)
            .skip(1)
            .filter(|&a| self.is_folded(tree, a))
            .last()
            .unwrap_or(id)
    }

    pub fn next(&self, tree: &Tree, id: NodeId) -> Option<NodeId> {
        let next = if self.is_folded(tree, id) {
            tree.subtree_end(id)
        } else {
            id + 1
        };
        ((next as usize) < tree.len()).then_some(next)
    }

    pub fn prev(&self, tree: &Tree, id: NodeId) -> Option<NodeId> {
        id.checked_sub(1).map(|p| self.visible(tree, p))
    }

    pub fn last(&self, tree: &Tree) -> Option<NodeId> {
        (tree.len() as NodeId)
            .checked_sub(1)
            .map(|id| self.visible(tree, id))
    }

    /// Selects the visible row holding `id`.
    pub fn select(&mut self, tree: &Tree, id: NodeId) {
        self.selected = Some(self.visible(tree, id));
    }

    /// Moves the selection by `steps` visible rows (negative: up).
    pub fn step(&mut self, tree: &Tree, steps: isize) {
        let Some(mut id) = self.selected.or((!tree.is_empty()).then_some(0)) else {
            return;
        };
        for _ in 0..steps.unsigned_abs() {
            let moved = if steps < 0 {
                self.prev(tree, id)
            } else {
                self.next(tree, id)
            };
            match moved {
                Some(m) => id = m,
                None => break,
            }
        }
        self.selected = Some(id);
    }

    /// Rows to show, scrolled so the selection stays in view.
    pub fn rows(&mut self, tree: &Tree, height: usize) -> Vec<NodeId> {
        if tree.is_empty() || height == 0 {
            return Vec::new();
        }
        let selected = self.visible(tree, self.selected.unwrap_or(0));
        let mut top = self.visible(tree, self.top.min(tree.len() as NodeId - 1));
        if selected < top {
            top = selected;
        } else if !self.walk(tree, top, height).contains(&selected) {
            top = selected;
            for _ in 1..height {
                match self.prev(tree, top) {
                    Some(p) => top = p,
                    None => break,
                }
            }
        }
        // Fill the window when the end is in view.
        let mut rows = self.walk(tree, top, height);
        while rows.len() < height {
            match self.prev(tree, top) {
                Some(p) => {
                    top = p;
                    rows.insert(0, p);
                }
                None => break,
            }
        }
        self.top = top;
        rows
    }

    fn walk(&self, tree: &Tree, from: NodeId, n: usize) -> Vec<NodeId> {
        std::iter::successors(Some(from), |&id| self.next(tree, id))
            .take(n)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use afpeek_core::Index;

    /// Tree of unnamed fields with these IDs.
    fn tree(fields: &[[u8; 3]]) -> Tree {
        let mut data = Vec::new();
        for id in fields {
            data.extend([0x5A, 0x00, 0x08]);
            data.extend(id);
            data.extend([0, 0, 0]);
        }
        Index::build(&data).tree
    }

    const BDT: [u8; 3] = [0xD3, 0xA8, 0xA8];
    const EDT: [u8; 3] = [0xD3, 0xA9, 0xA8];
    const BPG: [u8; 3] = [0xD3, 0xA8, 0xAF];
    const EPG: [u8; 3] = [0xD3, 0xA9, 0xAF];
    const BPT: [u8; 3] = [0xD3, 0xA8, 0x9B];
    const EPT: [u8; 3] = [0xD3, 0xA9, 0x9B];

    /// 0 BDT > (1 BPG > 2 BPT, 3 BPG > 4 BPT); 5 BDT.
    fn sample() -> Tree {
        tree(&[BDT, BPG, BPT, EPT, EPG, BPG, BPT, EPT, EPG, EDT, BDT, EDT])
    }

    #[test]
    fn pages_start_folded() {
        let t = sample();
        let view = TreeView::default();
        assert!(view.is_folded(&t, 1));
        assert!(!view.is_folded(&t, 0));
        assert!(!view.is_folded(&t, 2)); // no children
        assert_eq!(view.next(&t, 1), Some(3));
        assert_eq!(view.next(&t, 3), Some(5));
        assert_eq!(view.next(&t, 5), None);
        assert_eq!(view.prev(&t, 5), Some(3));
        assert_eq!(view.visible(&t, 4), 3);
        assert_eq!(view.last(&t), Some(5));
    }

    #[test]
    fn toggling_unfolds_and_refolds() {
        let t = sample();
        let mut view = TreeView::default();
        view.toggle(&t, 1);
        assert_eq!(view.next(&t, 1), Some(2));
        assert_eq!(view.prev(&t, 3), Some(2));
        view.toggle(&t, 0);
        assert_eq!(view.next(&t, 0), Some(5));
        assert_eq!(view.visible(&t, 2), 0);
        view.toggle(&t, 2); // leaf: no effect
        assert!(!view.is_folded(&t, 2));
    }

    #[test]
    fn steps_and_scrolls() {
        let t = sample();
        let mut view = TreeView::default();
        view.step(&t, 1);
        assert_eq!(view.selected(), Some(1));
        view.step(&t, 10);
        assert_eq!(view.selected(), Some(5));
        assert_eq!(view.rows(&t, 2), [3, 5]);
        view.step(&t, -2);
        assert_eq!(view.rows(&t, 2), [1, 3]);
        view.select(&t, 4);
        assert_eq!(view.selected(), Some(3));
        assert_eq!(view.rows(&t, 10), [0, 1, 3, 5]);
    }

    #[test]
    fn empty_tree() {
        let t = Tree::default();
        let mut view = TreeView::default();
        view.step(&t, 1);
        assert_eq!(view.selected(), None);
        assert!(view.rows(&t, 5).is_empty());
        assert_eq!(view.last(&t), None);
    }
}
