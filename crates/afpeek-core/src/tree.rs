//! Begin/End hierarchy, built during the indexing pass (MO:DCA ch. 4).

use crate::anomaly::{Anomaly, AnomalyKind};
use crate::index::{Index, Record};
use crate::introducer::{INTRODUCER_LEN, Introducer, SfId};
use crate::registry::{SfCategory, SfType};

/// Position of a record in [`Index::records`].
pub type RecIdx = u32;
/// Position of a node in [`Tree::nodes`].
pub type NodeId = u32;

pub const BEGIN_PAGE: SfId = SfId([0xD3, 0xA8, 0xAF]);
/// Page groups may nest (MO:DCA BNG, p. 151); other components never contain their own kind.
const PAGE_GROUP: SfCategory = SfCategory(0xAD);

/// A Begin/End pair and what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// ID of the Begin field.
    pub id: SfId,
    /// Raw EBCDIC token name: bytes 0–7 of every Begin (MO:DCA ch. 5, FOCA p. 125,
    /// Line Data p. 69). `None` when the field is shorter.
    pub name: Option<[u8; 8]>,
    pub parent: Option<NodeId>,
    pub begin: RecIdx,
    /// Last record inside, End included. `None` while still open.
    pub last: Option<RecIdx>,
    /// Whether `last` is the matching End (false when the End is missing).
    pub has_end: bool,
}

impl Node {
    pub fn is_page(&self) -> bool {
        self.id == BEGIN_PAGE
    }

    pub fn contains(&self, rec: RecIdx) -> bool {
        rec >= self.begin && self.last.is_none_or(|last| rec <= last)
    }
}

/// Nodes in document order (preorder): a node's descendants follow it contiguously.
#[derive(Debug, Default)]
pub struct Tree {
    nodes: Vec<Node>,
    pages: Vec<NodeId>,
    /// In a chunk: nodes of earlier chunks closed by this one.
    closes: Vec<Close>,
}

#[derive(Debug, Clone, Copy)]
struct Close {
    node: NodeId,
    last: RecIdx,
    has_end: bool,
}

impl Tree {
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id as usize]
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Begin Page nodes, in document order.
    pub fn pages(&self) -> &[NodeId] {
        &self.pages
    }

    /// 1-based page number of a Begin Page node.
    pub fn page_number(&self, id: NodeId) -> Option<usize> {
        self.pages.binary_search(&id).ok().map(|i| i + 1)
    }

    /// Innermost node containing `rec`.
    pub fn node_of(&self, rec: RecIdx) -> Option<NodeId> {
        let last_begun = self
            .nodes
            .partition_point(|n| n.begin <= rec)
            .checked_sub(1)?;
        self.ancestors(last_begun as NodeId)
            .find(|&id| self.node(id).contains(rec))
    }

    /// 1-based number of the page holding `rec`.
    pub fn page_of(&self, rec: RecIdx) -> Option<usize> {
        let node = self.node_of(rec)?;
        self.ancestors(node).find_map(|id| self.page_number(id))
    }

    /// `id`, then its parent, up to the root.
    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(Some(id), |&id| self.node(id).parent)
    }

    pub fn depth(&self, id: NodeId) -> usize {
        self.ancestors(id).count() - 1
    }

    pub fn has_children(&self, id: NodeId) -> bool {
        self.nodes
            .get(id as usize + 1)
            .is_some_and(|n| n.parent == Some(id))
    }

    /// First node after the descendants of `id`.
    pub fn subtree_end(&self, id: NodeId) -> NodeId {
        let next = id as usize + 1;
        let end = match self.node(id).last {
            Some(last) => next + self.nodes[next..].partition_point(|n| n.begin <= last),
            None => self.nodes.len(),
        };
        end as NodeId
    }

    /// Appends a chunk produced by [`IndexBuilder::advance`](crate::IndexBuilder::advance).
    pub(crate) fn append(&mut self, chunk: Tree) {
        self.nodes.extend(chunk.nodes);
        self.pages.extend(chunk.pages);
        for c in chunk.closes {
            self.close(c);
        }
    }

    fn close(&mut self, c: Close) {
        let node = &mut self.nodes[c.node as usize];
        node.last = Some(c.last);
        node.has_end = c.has_end;
    }
}

/// An open Begin on the stack.
#[derive(Debug, Clone, Copy)]
struct Open {
    node: NodeId,
    category: SfCategory,
    offset: u64,
    id: SfId,
}

/// The Begin/End stack of [`IndexBuilder`](crate::IndexBuilder).
#[derive(Debug, Default)]
pub(crate) struct TreeBuilder {
    stack: Vec<Open>,
    next_node: NodeId,
}

impl TreeBuilder {
    /// Id of the first node of `out`, which holds the latest nodes built
    /// (a fresh chunk, or the whole index so far).
    pub fn base(&self, out: &Index) -> NodeId {
        self.next_node - out.tree.nodes.len() as NodeId
    }

    /// Takes record `idx`, just pushed to `out`.
    pub fn record(
        &mut self,
        data: &[u8],
        rec: &Record,
        idx: RecIdx,
        out: &mut Index,
        base: NodeId,
    ) {
        let category = SfCategory::of(rec.id);
        match rec.id.type_code() {
            _ if rec.is_line_data() => {}
            SfType::BEGIN_CODE => {
                if let Some(&top) = self.stack.last()
                    && top.category == category
                    && category != PAGE_GROUP
                {
                    // A component inside its own kind: its End is missing.
                    self.stack.pop();
                    missing_end(top, idx - 1, rec.offset, out, base);
                }
                out.summary.begin(rec.id, self.stack.last().map(|o| o.id));
                let node = Node {
                    id: rec.id,
                    name: token_name(data, rec),
                    parent: self.stack.last().map(|o| o.node),
                    begin: idx,
                    last: None,
                    has_end: false,
                };
                let id = self.next_node;
                self.next_node += 1;
                if node.is_page() {
                    out.tree.pages.push(id);
                }
                out.tree.nodes.push(node);
                self.stack.push(Open {
                    node: id,
                    category,
                    offset: rec.offset,
                    id: rec.id,
                });
            }
            SfType::END_CODE => match self.stack.iter().rposition(|o| o.category == category) {
                Some(p) => {
                    // Begins opened since then lack their End.
                    for open in self.stack.drain(p + 1..).rev() {
                        missing_end(open, idx - 1, rec.offset, out, base);
                    }
                    let open = self.stack.pop().expect("found above");
                    close(out, base, open.node, idx, true);
                }
                None => out.anomalies.push(Anomaly::new(
                    rec.offset,
                    AnomalyKind::UnmatchedEnd { id: rec.id },
                )),
            },
            _ => {}
        }
    }

    /// Closes what is still open at the end of the file.
    pub fn finish(&mut self, end_offset: u64, last: RecIdx, out: &mut Index, base: NodeId) {
        while let Some(open) = self.stack.pop() {
            missing_end(open, last, end_offset, out, base);
        }
    }
}

fn missing_end(open: Open, last: RecIdx, at: u64, out: &mut Index, base: NodeId) {
    close(out, base, open.node, last, false);
    out.anomalies.push(Anomaly::new(
        at,
        AnomalyKind::MissingEnd {
            id: open.id,
            begin: open.offset,
        },
    ));
}

fn close(out: &mut Index, base: NodeId, node: NodeId, last: RecIdx, has_end: bool) {
    let c = Close {
        node,
        last,
        has_end,
    };
    match node.checked_sub(base) {
        Some(local) => out.tree.close(Close { node: local, ..c }),
        None => out.tree.closes.push(c),
    }
}

/// Bytes 0–7 of the data, after any extension.
fn token_name(data: &[u8], rec: &Record) -> Option<[u8; 8]> {
    let mut start = rec.offset as usize + usize::from(rec.prefix) + INTRODUCER_LEN;
    if rec.flags & Introducer::FLAG_EXTENSION != 0 {
        // A zero extension length still covers its own length byte.
        start += usize::from(*data.get(start)?).max(1);
    }
    data.get(start..rec.end() as usize)?.first_chunk().copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::Envelope;
    use crate::index::IndexBuilder;
    use crate::testutil::{BDT, BNG, BPG, BPT, EDT, ENG, EPG, EPT, SfBuilder, ebcdic, rdw};

    fn sf(id: [u8; 3], name: &str) -> Vec<u8> {
        SfBuilder::new(id).data(&ebcdic(name)).build()
    }

    fn file(fields: &[Vec<u8>]) -> Vec<u8> {
        fields.concat()
    }

    fn names(index: &Index) -> Vec<String> {
        index
            .tree
            .nodes()
            .iter()
            .map(|n| {
                crate::ebcdic::decode_printable(&n.name.unwrap_or([0x40; 8]), Default::default())
            })
            .collect()
    }

    fn kinds(index: &Index) -> Vec<AnomalyKind> {
        index.anomalies.iter().map(|a| a.kind).collect()
    }

    /// BDT, BNG with 2 pages (the first holding a text object), EDT.
    fn document() -> Vec<u8> {
        file(&[
            sf(BDT, "DOC1"),
            sf(BNG, "GROUP1"),
            sf(BPG, "PAGE1"),
            sf(BPT, "TEXT1"),
            sf(EPT, "TEXT1"),
            sf(EPG, "PAGE1"),
            sf(BPG, "PAGE2"),
            sf(EPG, "PAGE2"),
            sf(ENG, "GROUP1"),
            sf(EDT, "DOC1"),
        ])
    }

    #[test]
    fn builds_nested_nodes() {
        let index = Index::build(&document());
        assert!(index.anomalies.is_empty(), "{:?}", index.anomalies);
        let tree = &index.tree;
        assert_eq!(names(&index), ["DOC1", "GROUP1", "PAGE1", "TEXT1", "PAGE2"]);
        let parents: Vec<_> = tree.nodes().iter().map(|n| n.parent).collect();
        assert_eq!(parents, [None, Some(0), Some(1), Some(2), Some(1)]);
        assert_eq!(tree.node(0).last, Some(9));
        assert_eq!(tree.node(2).last, Some(5));
        assert!(tree.nodes().iter().all(|n| n.has_end));
        assert_eq!(tree.pages(), [2, 4]);
        assert_eq!(tree.page_number(4), Some(2));
        assert_eq!(tree.page_number(3), None);
    }

    #[test]
    fn navigates_tree() {
        let index = Index::build(&document());
        let tree = &index.tree;
        assert_eq!(tree.node_of(3), Some(3)); // BPT
        assert_eq!(tree.node_of(5), Some(2)); // EPG
        assert_eq!(tree.node_of(6), Some(4)); // second BPG
        assert_eq!(tree.node_of(8), Some(1)); // ENG
        assert_eq!(tree.depth(3), 3);
        assert_eq!(tree.ancestors(3).collect::<Vec<_>>(), [3, 2, 1, 0]);
        assert!(tree.has_children(2) && !tree.has_children(3) && !tree.has_children(4));
        assert_eq!(tree.subtree_end(2), 4);
        assert_eq!(tree.subtree_end(1), 5);
        assert_eq!(tree.subtree_end(0), 5);
    }

    #[test]
    fn begin_of_same_kind_closes_page_without_end() {
        let data = file(&[sf(BPG, "P1"), sf(BPG, "P2"), sf(EPG, "P2")]);
        let index = Index::build(&data);
        let tree = &index.tree;
        assert_eq!(tree.node(1).parent, None);
        assert_eq!((tree.node(0).last, tree.node(0).has_end), (Some(0), false));
        assert_eq!(tree.node(1).last, Some(2));
        assert_eq!(
            index.anomalies,
            [Anomaly::new(
                data.len() as u64 / 3,
                AnomalyKind::MissingEnd {
                    id: SfId(BPG),
                    begin: 0
                }
            )]
        );
    }

    #[test]
    fn page_groups_nest() {
        let data = file(&[sf(BNG, "G1"), sf(BNG, "G2"), sf(ENG, "G2"), sf(ENG, "G1")]);
        let index = Index::build(&data);
        assert!(index.anomalies.is_empty());
        assert_eq!(index.tree.node(1).parent, Some(0));
    }

    #[test]
    fn end_closes_inner_nodes_missing_their_end() {
        // EPT missing: EPG closes both.
        let data = file(&[sf(BPG, "P1"), sf(BPT, "T1"), sf(EPG, "P1")]);
        let index = Index::build(&data);
        let tree = &index.tree;
        assert_eq!((tree.node(1).last, tree.node(1).has_end), (Some(1), false));
        assert_eq!((tree.node(0).last, tree.node(0).has_end), (Some(2), true));
        assert!(matches!(
            kinds(&index)[..],
            [AnomalyKind::MissingEnd { id: SfId(BPT), .. }]
        ));
    }

    #[test]
    fn reports_end_without_begin() {
        let data = file(&[sf(BPG, "P1"), sf(EPG, "P1"), sf(EPG, "P1")]);
        let index = Index::build(&data);
        assert_eq!(kinds(&index), [AnomalyKind::UnmatchedEnd { id: SfId(EPG) }]);
        assert_eq!(index.anomalies[0].offset, 2 * 17);
    }

    #[test]
    fn closes_open_nodes_at_end_of_file() {
        let data = file(&[sf(BDT, "D"), sf(BPG, "P1")]);
        let index = Index::build(&data);
        assert_eq!(index.tree.node(0).last, Some(1));
        assert_eq!(index.tree.node(1).last, Some(1));
        // Innermost first, both at the end of the file.
        assert!(matches!(
            kinds(&index)[..],
            [
                AnomalyKind::MissingEnd { id: SfId(BPG), .. },
                AnomalyKind::MissingEnd { id: SfId(BDT), .. }
            ]
        ));
        assert!(
            index
                .anomalies
                .iter()
                .all(|a| a.offset == data.len() as u64)
        );
    }

    #[test]
    fn name_follows_extension_and_may_be_absent() {
        let data = file(&[
            SfBuilder::new(BPG)
                .extension(b"EXT")
                .data(&ebcdic("PAGE1"))
                .build(),
            SfBuilder::new(BPT).data(b"short").build(),
            SfBuilder::new(EPT).build(),
            SfBuilder::new(EPG).build(),
        ]);
        let index = Index::build(&data);
        assert!(index.anomalies.is_empty());
        assert_eq!(names(&index)[0], "PAGE1");
        assert_eq!(index.tree.node(1).name, None);
    }

    #[test]
    fn names_under_rdw() {
        let data: Vec<u8> = [sf(BPG, "PAGE1"), sf(EPG, "PAGE1")]
            .iter()
            .flat_map(|f| rdw(f))
            .collect();
        let index = Index::build_with(&data, Envelope::Rdw);
        assert_eq!(names(&index), ["PAGE1"]);
        assert!(index.tree.node(0).has_end);
    }

    #[test]
    fn chunks_add_up_to_one_pass() {
        let mut data = document();
        data.extend(sf(BPG, "OPEN")); // left open at the end
        let whole = Index::build(&data);

        let mut builder = IndexBuilder::new(&data, Envelope::Sf);
        let mut all = Index::default();
        loop {
            let mut chunk = Index::default();
            let progress = builder.advance(1, &mut chunk);
            all.append(chunk);
            if progress.is_complete() {
                break;
            }
        }
        assert_eq!(all.tree.nodes(), whole.tree.nodes());
        assert_eq!(all.tree.pages(), whole.tree.pages());
        assert_eq!(all.anomalies, whole.anomalies);
        assert!(all.tree.node(0).has_end);
    }

    #[test]
    fn node_of_before_any_node() {
        let data = file(&[
            SfBuilder::new([0xD3, 0xEE, 0xEE]).build(),
            sf(BPG, "P"),
            sf(EPG, "P"),
        ]);
        let index = Index::build(&data);
        assert_eq!(index.tree.node_of(0), None);
        assert_eq!(index.tree.node_of(1), Some(0));
    }
}
