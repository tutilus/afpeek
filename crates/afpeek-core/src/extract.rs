//! Writes a part of the file on its own: a page as a document, a resource, the
//! object a container holds, the text of pages. Bytes are copied from the file,
//! never rebuilt, so the envelope is kept; the file itself is only read.

use std::{
    io::{self, Write},
    ops::Range,
};

use crate::ebcdic::{self, CodePage};
use crate::index::{Index, Progress};
use crate::introducer::{SfId, SfLayout};
use crate::text;
use crate::tree::{BEGIN_PAGE, NodeId, RecIdx, Tree};

const BDT: SfId = SfId([0xD3, 0xA8, 0xA8]);
const BNG: SfId = SfId([0xD3, 0xA8, 0xAD]);
const BDI: SfId = SfId([0xD3, 0xA8, 0xA7]);
const BRG: SfId = SfId([0xD3, 0xA8, 0xC6]);
const BRS: SfId = SfId([0xD3, 0xA8, 0xCE]);
const BOC: SfId = SfId([0xD3, 0xA8, 0x92]);
const BPF: SfId = SfId([0xD3, 0xA8, 0xA5]);
const IMM: SfId = SfId([0xD3, 0xAB, 0xCC]);
const LLE: SfId = SfId([0xD3, 0xB4, 0x90]);
const OCD: SfId = SfId([0xD3, 0xEE, 0x92]);
const PTX: SfId = SfId([0xD3, 0xEE, 0x9B]);

/// Characters of text count for more than bytes copied.
const TEXT_COST: u64 = 16;

/// What is written of a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// A document of its own: the resource groups before the document, what
    /// applies to the node in its document and page groups, then the node.
    Document,
    /// Its records, from Begin to End.
    Records,
    /// What its BRS and ERS hold.
    Resource,
    /// The object data of its object container: a font, a PDF page, an image…
    Content,
    /// The text of its PTX records, in UTF-8.
    Text,
}

impl Format {
    /// Formats `node` can be written in, the most useful first.
    pub fn of(index: &Index, node: NodeId) -> Vec<Format> {
        let tree = &index.tree;
        let has = |id| find(index, node, id).is_some();
        let mut formats = match tree.node(node).id {
            BDT => vec![Format::Document],
            // The file as it is.
            BPF => return Vec::new(),
            BEGIN_PAGE | BNG => {
                let in_document = tree.ancestors(node).any(|n| tree.node(n).id == BDT);
                let document = in_document.then_some(Format::Document);
                document.into_iter().chain([Format::Records]).collect()
            }
            BRS if tree.has_children(node) => vec![Format::Resource, Format::Records],
            _ => vec![Format::Records],
        };
        let is_container = match tree.node(node).id {
            BOC => true,
            BRS => tree
                .nodes()
                .get(node as usize + 1)
                .is_some_and(|n| n.parent == Some(node) && n.id == BOC),
            _ => false,
        };
        if is_container && has(OCD) {
            formats.insert(0, Format::Content);
        }
        if has(PTX) {
            formats.push(Format::Text);
        }
        formats
    }

    /// File extension, without the dot: told by its first bytes for a content.
    pub fn extension(self, data: &[u8], index: &Index, node: NodeId) -> &'static str {
        match self {
            Format::Document | Format::Records | Format::Resource => "afp",
            Format::Text => "txt",
            Format::Content => {
                let first = find(index, node, OCD).map(|r| object_data(data, index, r));
                let start = first.map_or(&[][..], |r| &data[r.start as usize..r.end as usize]);
                SIGNATURES
                    .iter()
                    .find(|(magic, _)| start.starts_with(magic))
                    .map_or("bin", |&(_, ext)| ext)
            }
        }
    }
}

/// First bytes of what object containers commonly hold.
static SIGNATURES: &[(&[u8], &str)] = &[
    (&[0x00, 0x01, 0x00, 0x00], "ttf"),
    (b"true", "ttf"),
    (b"ttcf", "ttc"),
    (b"OTTO", "otf"),
    (b"%PDF", "pdf"),
    (b"%!PS", "ps"),
    (&[0xFF, 0xD8, 0xFF], "jpg"),
    (b"\x89PNG", "png"),
    (b"GIF8", "gif"),
    (b"II*\0", "tif"),
    (b"MM\0*", "tif"),
    (b"<svg", "svg"),
];

/// Base name for the file `node` is written to: its page number or its name, with
/// characters any system accepts.
pub fn base_name(tree: &Tree, node: NodeId, cp: CodePage) -> String {
    if let Some(n) = tree.page_number(node) {
        return format!("page-{n}");
    }
    let name = tree.node(node).name;
    let name = name.map_or_else(String::new, |n| ebcdic::decode_printable(&n, cp));
    let safe = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
    let name: String = name
        .trim()
        .chars()
        .map(|c| if safe(c) { c } else { '_' })
        .collect();
    if name.is_empty() {
        format!("node-{node}")
    } else {
        name
    }
}

/// First record of type `id` in `node`.
fn find(index: &Index, node: NodeId, id: SfId) -> Option<RecIdx> {
    let range = records(index, node);
    let start = range.start;
    let found = index.records[range.start as usize..range.end as usize]
        .iter()
        .position(|r| r.id == id)?;
    Some(start + found as RecIdx)
}

/// Records of `node`, Begin and End included, as far as they are indexed.
fn records(index: &Index, node: NodeId) -> Range<RecIdx> {
    let node = index.tree.node(node);
    let end = node.last.map_or(index.records.len() as RecIdx, |l| l + 1);
    node.begin..end
}

fn object_data(data: &[u8], index: &Index, rec: RecIdx) -> Range<u64> {
    SfLayout::compute(data, &index.records[rec as usize]).0.data
}

/// Copy in progress, advancing by budget like indexing and search.
#[derive(Debug)]
pub struct Extraction {
    work: Work,
    progress: Progress,
    /// A Begin written has no End in the file: neither has the copy.
    pub missing_end: bool,
}

#[derive(Debug)]
enum Work {
    /// Ranges of the file, the last one first.
    Copy(Vec<Range<u64>>),
    /// Object data or text of the records of a node.
    Read {
        next: RecIdx,
        end: RecIdx,
        /// Code page of the text; object data if none.
        text: Option<CodePage>,
        /// Something was written: pages are then set apart.
        started: bool,
    },
}

impl Extraction {
    /// `None` while the end of `node` is not indexed, or if `format` is not one of
    /// [`Format::of`]. `cp` reads text.
    pub fn new(index: &Index, node: NodeId, format: Format, cp: CodePage) -> Option<Self> {
        index.tree.node(node).last?;
        if !Format::of(index, node).contains(&format) {
            return None;
        }
        let all = records(index, node);
        let mut missing_end = !index.tree.node(node).has_end;
        let parts = match format {
            Format::Records => vec![all],
            Format::Resource => {
                let end = all.end - RecIdx::from(!missing_end);
                // The BRS is left out: what matters is whether what it holds ends.
                missing_end = index.tree.nodes()
                    [node as usize + 1..index.tree.subtree_end(node) as usize]
                    .iter()
                    .any(|n| !n.has_end);
                let inside = all.start + 1..end;
                vec![inside]
            }
            Format::Document => document(index, node, &mut missing_end),
            Format::Content | Format::Text => {
                let offset = |r: RecIdx| index.records[r as usize].offset;
                return Some(Self {
                    progress: Progress {
                        done: 0,
                        total: index.records[all.end as usize - 1].end() - offset(all.start),
                    },
                    work: Work::Read {
                        next: all.start,
                        end: all.end,
                        text: (format == Format::Text).then_some(cp),
                        started: false,
                    },
                    missing_end: false,
                });
            }
        };
        // Records as bytes: those that follow each other in one range. Bytes
        // between records, which belong to none, are left out.
        let mut ranges: Vec<Range<u64>> = Vec::new();
        for rec in parts.into_iter().flatten() {
            let rec = &index.records[rec as usize];
            match ranges.last_mut() {
                Some(last) if last.end == rec.offset => last.end = rec.end(),
                _ => ranges.push(rec.offset..rec.end()),
            }
        }
        let total = ranges.iter().map(|r| r.end - r.start).sum();
        ranges.reverse();
        Some(Self {
            work: Work::Copy(ranges),
            progress: Progress { done: 0, total },
            missing_end,
        })
    }

    pub fn progress(&self) -> Progress {
        self.progress
    }

    /// Writes about `budget` bytes more. `data` and `index` are those of the same
    /// file, the latter possibly grown since.
    pub fn advance(
        &mut self,
        data: &[u8],
        index: &Index,
        budget: usize,
        out: &mut impl Write,
    ) -> io::Result<Progress> {
        let mut left = budget.max(1) as u64;
        match &mut self.work {
            Work::Copy(ranges) => {
                while left > 0
                    && let Some(range) = ranges.last_mut()
                {
                    let stop = range.end.min(range.start.saturating_add(left));
                    let bytes = data.get(range.start as usize..stop as usize);
                    out.write_all(bytes.unwrap_or_default())?;
                    let n = stop - range.start;
                    left -= n;
                    self.progress.done += n;
                    range.start = stop;
                    if range.is_empty() {
                        ranges.pop();
                    }
                }
            }
            Work::Read {
                next,
                end,
                text,
                started,
            } => {
                let mut glyphs = Vec::new();
                let start = self.progress.total;
                let mut reached = None;
                while left > 0 && *next < *end {
                    let i = *next;
                    let rec = &index.records[i as usize];
                    *next += 1;
                    reached = Some(rec.end());
                    let mut cost = 16;
                    match text {
                        None if rec.id == OCD => {
                            let range = object_data(data, index, i);
                            out.write_all(&data[range.start as usize..range.end as usize])?;
                            cost += rec.span();
                        }
                        Some(_) if rec.id == BEGIN_PAGE && *started => out.write_all(b"\n")?,
                        Some(cp) if rec.id == PTX => {
                            let range = object_data(data, index, i);
                            let single = |b| cp.char(b);
                            text::glyphs(data, range, single, usize::MAX, &mut glyphs);
                            if !glyphs.is_empty() {
                                writeln!(out, "{}", text::line(&glyphs, "\n").trim_end())?;
                                *started = true;
                            }
                            cost += TEXT_COST * rec.span();
                        }
                        _ => {}
                    }
                    left = left.saturating_sub(cost);
                }
                // Progress is where reading got in the file, within the node.
                let last = index.records[*end as usize - 1].end();
                self.progress.done = match reached {
                    _ if next == end => start,
                    Some(offset) => start - (last - offset),
                    None => self.progress.done,
                };
            }
        }
        Ok(self.progress)
    }
}

/// Records making `node` a document of its own (MO:DCA p. 82, 83, 88):
///
/// - the resource groups before its document;
/// - the Begin of its document and page groups, with what comes there before it
///   and may apply to it: tags, medium maps, resource environment groups; not the
///   other pages and groups, nor the links, which lead to them;
/// - among the Invoke Medium Maps, only the last one, the one in effect, even if
///   another page group holds it;
/// - the node, and the Ends.
///
/// A document index is left out, its offsets being those of the whole document.
fn document(index: &Index, node: NodeId, missing_end: &mut bool) -> Vec<Range<RecIdx>> {
    let tree = &index.tree;
    let mut path: Vec<NodeId> = tree.ancestors(node).collect();
    // From the document down to the node.
    match path.iter().position(|&n| tree.node(n).id == BDT) {
        Some(document) => path.truncate(document + 1),
        None => return vec![records(index, node)],
    }
    path.reverse();
    let root = path[0];
    let mut out = Vec::new();
    for sibling in children(tree, tree.node(root).parent, root) {
        if tree.node(sibling).id == BRG {
            out.push(records(index, sibling));
        }
    }

    let begin = tree.node(node).begin;
    let first = tree.node(root).begin;
    let medium_map = index.records[first as usize..begin as usize]
        .iter()
        .rposition(|r| r.id == IMM)
        .map(|i| first + i as RecIdx);
    for pair in path.windows(2) {
        let (container, inner) = (pair[0], pair[1]);
        let own = |range: Range<RecIdx>, out: &mut Vec<Range<RecIdx>>| {
            out.extend(range.filter_map(|r| {
                let id = index.records[r as usize].id;
                let kept = match id {
                    IMM => Some(r) == medium_map,
                    LLE => false,
                    _ => true,
                };
                kept.then_some(r..r + 1)
            }));
        };
        let mut pos = tree.node(container).begin;
        for child in children(tree, Some(container), inner) {
            let range = records(index, child);
            own(pos..range.start, &mut out);
            pos = range.end;
            match tree.node(child).id {
                BEGIN_PAGE | BNG | BDI => {
                    out.extend(medium_map.filter(|m| range.contains(m)).map(|m| m..m + 1));
                }
                _ => out.push(range),
            }
        }
        own(pos..tree.node(inner).begin, &mut out);
    }
    out.push(records(index, node));
    for &container in path.iter().rev().skip(1) {
        match tree.node(container) {
            n if n.has_end => out.extend(n.last.map(|l| l..l + 1)),
            _ => *missing_end = true,
        }
    }
    out
}

/// Children of `parent` (roots if none) before `stop`, one of them.
fn children(tree: &Tree, parent: Option<NodeId>, stop: NodeId) -> impl Iterator<Item = NodeId> {
    let first = parent.map_or(0, |p| p + 1);
    std::iter::successors(Some(first), |&n| Some(tree.subtree_end(n)))
        .take_while(move |&n| n < stop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry;
    use crate::testutil::{BDT as DOC, BNG as GROUP, BPG, EDT, ENG, EPG, NOP, SfBuilder, ebcdic};

    const CP: CodePage = CodePage::Cp500;

    fn file(fields: &[([u8; 3], &str)]) -> Vec<u8> {
        let build = |&(id, name): &([u8; 3], &str)| SfBuilder::new(id).data(&ebcdic(name)).build();
        fields.iter().flat_map(build).collect()
    }

    /// Writes the extraction in steps of `budget` bytes.
    fn run(data: &[u8], index: &Index, node: NodeId, format: Format, budget: usize) -> Vec<u8> {
        let mut extraction = Extraction::new(index, node, format, CP).unwrap();
        let mut out = Vec::new();
        let mut done = 0;
        loop {
            let progress = extraction.advance(data, index, budget, &mut out).unwrap();
            assert!(progress.done >= done && progress.done <= progress.total);
            done = progress.done;
            if progress.is_complete() {
                return out;
            }
        }
    }

    /// `acronym name` of each record.
    fn outline(data: &[u8]) -> Vec<String> {
        let index = Index::build(data);
        assert!(index.anomalies.is_empty(), "{:?}", index.anomalies);
        let records = index.records.iter().enumerate();
        records
            .map(|(i, r)| {
                let acronym = registry::sf(r.id).unwrap().acronym;
                let name = crate::describe(data, &index.records, i, CP, 8).unwrap_or_default();
                format!("{acronym} {name}")
            })
            .collect()
    }

    fn two_groups() -> Vec<u8> {
        file(&[
            (BRG.0, "RG1"),
            ([0xD3, 0xA9, 0xC6], "RG1"),
            (BDI.0, "INDEX"),
            ([0xD3, 0xA9, 0xA7], "INDEX"),
            (DOC, "DOC"),
            (NOP, "COMMENT"),
            (IMM.0, "MM1"),
            (GROUP, "G1"),
            (IMM.0, "MM2"),
            (BPG, "P1"),
            (EPG, "P1"),
            (ENG, "G1"),
            (GROUP, "G2"),
            (NOP, "TAG"),
            (BPG, "P2"),
            (EPG, "P2"),
            (BPG, "P3"),
            (NOP, "TEXT"),
            (EPG, "P3"),
            (ENG, "G2"),
            (EDT, "DOC"),
        ])
    }

    #[test]
    fn page_becomes_a_document() {
        let data = two_groups();
        let index = Index::build(&data);
        let pages = index.tree.pages();
        for budget in [1, 20, usize::MAX] {
            let page = run(&data, &index, pages[2], Format::Document, budget);
            assert_eq!(
                outline(&page),
                [
                    "BRG RG1",
                    "ERG RG1",
                    "BDT DOC",
                    "NOP COMMENT",
                    // In effect since the first group.
                    "IMM MM2",
                    "BNG G2",
                    "NOP TAG",
                    "BPG P3",
                    "NOP TEXT",
                    "EPG P3",
                    "ENG G2",
                    "EDT DOC",
                ]
            );
        }
        let alone = run(&data, &index, pages[0], Format::Records, 5);
        assert_eq!(outline(&alone), ["BPG P1", "EPG P1"]);
        let first = run(&data, &index, pages[0], Format::Document, usize::MAX);
        assert_eq!(
            outline(&first)[3..7],
            ["NOP COMMENT", "BNG G1", "IMM MM2", "BPG P1"]
        );
        // A group with its pages, and the document without its index.
        let group = index.tree.node(pages[1]).parent.unwrap();
        let group = outline(&run(&data, &index, group, Format::Document, usize::MAX));
        assert_eq!(group.len(), 14);
        let document = index
            .tree
            .node(index.tree.node(pages[1]).parent.unwrap())
            .parent;
        let document = outline(&run(&data, &index, document.unwrap(), Format::Document, 7));
        assert_eq!(document.len(), 19);
        assert!(!document.contains(&"BDI INDEX".to_owned()));
    }

    #[test]
    fn missing_ends_are_told() {
        let data = file(&[
            (DOC, "DOC"),
            (BPG, "P1"),
            (BPG, "P2"),
            (EPG, "P2"),
            (EDT, "DOC"),
        ]);
        let index = Index::build(&data);
        let pages = index.tree.pages();
        let missing = |node, format| {
            Extraction::new(&index, node, format, CP)
                .unwrap()
                .missing_end
        };
        assert!(missing(pages[0], Format::Document));
        assert!(missing(pages[0], Format::Records));
        assert!(!missing(pages[1], Format::Document));
    }

    #[test]
    fn bytes_between_records_are_left_out() {
        let mut data = file(&[(BPG, "P1"), (NOP, "A")]);
        data.extend([1, 2, 3]);
        data.extend(file(&[(EPG, "P1")]));
        let index = Index::build(&data);
        let page = run(&data, &index, 0, Format::Records, usize::MAX);
        assert_eq!(outline(&page), ["BPG P1", "NOP A", "EPG P1"]);
        // No document around it.
        assert_eq!(Format::of(&index, 0), [Format::Records]);
        assert!(Extraction::new(&index, 0, Format::Document, CP).is_none());
    }

    #[test]
    fn nothing_before_the_end_is_indexed() {
        let data = two_groups();
        let mut index = Index::default();
        crate::IndexBuilder::new(&data, crate::Envelope::Sf).advance(150, &mut index);
        let mut nodes = 0..index.tree.len() as u32;
        let document = nodes.find(|&n| index.tree.node(n).id == BDT).unwrap();
        assert_eq!(index.tree.node(document).last, None);
        assert!(Extraction::new(&index, document, Format::Document, CP).is_none());
    }

    #[test]
    fn names_are_safe() {
        let data = file(&[(DOC, "A/B:C"), (BPG, "P1"), (EPG, "P1"), (EDT, "")]);
        let index = Index::build(&data);
        assert_eq!(base_name(&index.tree, 0, CP), "A_B_C");
        assert_eq!(base_name(&index.tree, 1, CP), "page-1");
    }
}
