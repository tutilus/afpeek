//! Pending changes: records replaced or deleted, laid over the file, which is
//! never modified, until [`Save`] writes the result elsewhere.

use std::{
    collections::BTreeMap,
    fmt,
    io::{self, Write},
    ops::Range,
};

use memchr::memmem;

use crate::envelope::RDW_LEN;
use crate::index::{Index, Progress, Record};
use crate::introducer::{SfId, SfLayout};
use crate::registry::{self, syntax::Content};
use crate::search::TextEncoding;
use crate::summary::REFERENCES;
use crate::text::{self, ESCAPE, Holder, Runs};
use crate::tree::{NodeId, RecIdx};

const BDT: SfId = SfId([0xD3, 0xA8, 0xA8]);
const BDI: SfId = SfId([0xD3, 0xA8, 0xA7]);
const BMM: SfId = SfId([0xD3, 0xA8, 0xCC]);
const BRG: SfId = SfId([0xD3, 0xA8, 0xC6]);
const BRS: SfId = SfId([0xD3, 0xA8, 0xCE]);
const IMM: SfId = SfId([0xD3, 0xAB, 0xCC]);

/// Most data a structured field holds: lengths go up to 32,767 (MO:DCA p. 20).
const MAX_LENGTH: usize = 32_767;
/// Most data a control sequence holds after LENGTH and TYPE (PTOCA p. 115).
const MAX_SEQUENCE: usize = 253;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// Only the text of PTX records can be edited.
    NotText,
    NoSuchText,
    Deleted,
    /// Character with no code in the text's encoding.
    Unencodable(char),
    /// The record would be longer than a structured field can be.
    TooLong {
        length: usize,
    },
    /// Text the printer does not present: it goes with glyph IDs.
    Glyphs,
    /// Text whose length a UCT gives: only text of the same length replaces it.
    Complex,
    /// Text repeated by an RPS.
    Repeated,
    /// Bytes that cannot be shown as characters, and would be lost.
    Undecodable,
    /// The characters would read as the start of a control sequence.
    ControlSequence,
    /// Read again, the text would not be the one typed: its encoding is guessed
    /// from its bytes, which do not always tell.
    Ambiguous,
    /// The end of the element is not indexed yet.
    NotIndexed,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::NotText => write!(f, "only the text of PTX records can be edited"),
            EditError::NoSuchText => write!(f, "no text here"),
            EditError::Deleted => write!(f, "deleted"),
            EditError::Unencodable(c) => write!(f, "{c:?} has no code in this text's encoding"),
            EditError::TooLong { length } => {
                write!(f, "record too long: {length} bytes, {MAX_LENGTH} at most")
            }
            EditError::Glyphs => write!(
                f,
                "not what is printed: glyph IDs are, this text only describes them"
            ),
            EditError::Complex => write!(f, "complex text: only as many bytes can replace it"),
            EditError::Repeated => write!(f, "text repeated by an RPS cannot be edited"),
            EditError::Undecodable => write!(f, "not valid UTF-16 text"),
            EditError::ControlSequence => write!(f, "this text would read as a control sequence"),
            EditError::Ambiguous => write!(f, "this text would not be read back as typed"),
            EditError::NotIndexed => write!(f, "its end is not indexed yet, try again later"),
        }
    }
}

impl std::error::Error for EditError {}

/// A record as changed, on its own: `record` is at offset 0 of `bytes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited {
    pub bytes: Vec<u8>,
    pub record: Record,
}

/// A piece of text of a PTX, placed as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment {
    /// In the record, its first byte being at 0.
    pub range: Range<u64>,
    /// Every character, control characters included, so that it encodes back.
    pub text: String,
    /// Why it cannot be freely changed, if so.
    pub limit: Option<EditError>,
}

#[derive(Debug, Clone)]
enum Step {
    Delete(Range<RecIdx>),
    Replace(RecIdx, Edited),
}

/// A pending change, for a summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Deleted(Range<RecIdx>),
    Edited(RecIdx),
}

/// Pending changes, undone one by one.
#[derive(Debug, Default)]
pub struct Edits {
    steps: Vec<Step>,
    /// Result of the steps: disjoint, in file order.
    deleted: Vec<Range<RecIdx>>,
    replaced: BTreeMap<RecIdx, Edited>,
    /// Counts changes and undos, to know what was saved.
    revision: u64,
    saved: u64,
}

impl Edits {
    /// Steps that can be undone.
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Whether changes were made since the last save.
    pub fn is_unsaved(&self) -> bool {
        !self.is_empty() && self.revision != self.saved
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// `revision` was written.
    pub fn mark_saved(&mut self, revision: u64) {
        self.saved = revision;
    }

    pub fn is_deleted(&self, rec: RecIdx) -> bool {
        let i = self.deleted.partition_point(|r| r.end <= rec);
        self.deleted.get(i).is_some_and(|r| r.contains(&rec))
    }

    /// The record as changed, if it was.
    pub fn edited(&self, rec: RecIdx) -> Option<&Edited> {
        self.replaced.get(&rec)
    }

    /// What differs from the file, in file order.
    pub fn changes(&self) -> Vec<Change> {
        let deleted = self.deleted.iter().cloned().map(Change::Deleted);
        let edited = self.replaced.keys().copied();
        let edited = edited.filter(|&r| !self.is_deleted(r)).map(Change::Edited);
        let mut changes: Vec<_> = deleted.chain(edited).collect();
        changes.sort_by_key(|c| match c {
            Change::Deleted(r) => r.start,
            Change::Edited(r) => *r,
        });
        changes
    }

    fn push(&mut self, step: Step) {
        self.apply(&step);
        self.steps.push(step);
        self.revision += 1;
    }

    fn apply(&mut self, step: &Step) {
        match step {
            Step::Replace(rec, edited) => {
                self.replaced.insert(*rec, edited.clone());
            }
            Step::Delete(range) => {
                let mut range = range.clone();
                self.deleted.retain(|r| {
                    let apart = r.end < range.start || range.end < r.start;
                    if !apart {
                        range = range.start.min(r.start)..range.end.max(r.end);
                    }
                    apart
                });
                let at = self.deleted.partition_point(|r| r.start < range.start);
                self.deleted.insert(at, range);
            }
        }
    }

    /// Undoes the last change, returning the first record it was about.
    pub fn undo(&mut self) -> Option<RecIdx> {
        let last = self.steps.pop()?;
        self.revision += 1;
        self.deleted.clear();
        self.replaced.clear();
        for step in std::mem::take(&mut self.steps) {
            self.apply(&step);
            self.steps.push(step);
        }
        Some(match last {
            Step::Delete(range) => range.start,
            Step::Replace(rec, _) => rec,
        })
    }

    /// Records to delete along with `rec`: the whole element if it begins or ends
    /// one, as a Begin without its End makes a file invalid.
    pub fn deletion(&self, index: &Index, rec: RecIdx) -> Result<Range<RecIdx>, EditError> {
        if self.is_deleted(rec) {
            return Err(EditError::Deleted);
        }
        let node = index.tree.node_of(rec).map(|id| index.tree.node(id));
        match node {
            Some(n) if n.begin == rec || (n.has_end && n.last == Some(rec)) => {
                let last = n.last.ok_or(EditError::NotIndexed)?;
                Ok(n.begin..last + 1)
            }
            _ => Ok(rec..rec + 1),
        }
    }

    pub fn delete(&mut self, range: Range<RecIdx>) {
        if !range.is_empty() {
            self.push(Step::Delete(range));
        }
    }

    /// The record as it is now, on its own.
    fn current(&self, data: &[u8], index: &Index, rec: RecIdx) -> Edited {
        if let Some(edited) = self.edited(rec) {
            return edited.clone();
        }
        let record = index.records[rec as usize];
        let end = record.end().min(data.len() as u64);
        Edited {
            bytes: data[record.offset as usize..end as usize].to_vec(),
            record: Record {
                offset: 0,
                ..record
            },
        }
    }

    /// The pieces of text of a PTX, as changed. `encoding` reads characters of one
    /// byte; UTF-16BE is recognized.
    pub fn fragments(
        &self,
        data: &[u8],
        index: &Index,
        rec: RecIdx,
        encoding: TextEncoding,
    ) -> Result<Vec<Fragment>, EditError> {
        if self.is_deleted(rec) {
            return Err(EditError::Deleted);
        }
        let Edited { bytes, record } = self.current(data, index, rec);
        let runs = runs(&bytes, &record)?;
        Ok(runs
            .map(|run| {
                let raw = &bytes[run.range.start as usize..run.range.end as usize];
                let single = |b| single_char(b, encoding);
                let text: String = text::chars(raw, run.wide, single).map(|(c, _)| c).collect();
                let limit = match run.holder {
                    Holder::Glyphs => Some(EditError::Glyphs),
                    Holder::Complex => Some(EditError::Complex),
                    Holder::Repeated => Some(EditError::Repeated),
                    _ if text.contains(char::REPLACEMENT_CHARACTER) => Some(EditError::Undecodable),
                    _ => None,
                };
                Fragment {
                    range: run.range,
                    text,
                    limit,
                }
            })
            .collect())
    }

    /// Replaces the text of fragment `n` of a PTX, in the encoding it is in, and
    /// the lengths of what holds it. What follows on the line does not move.
    /// Returns whether anything changed.
    pub fn set_text(
        &mut self,
        data: &[u8],
        index: &Index,
        rec: RecIdx,
        n: usize,
        new: &str,
        encoding: TextEncoding,
    ) -> Result<bool, EditError> {
        let fragments = self.fragments(data, index, rec, encoding)?;
        let fragment = fragments.get(n).ok_or(EditError::NoSuchText)?;
        if fragment.text == new {
            return Ok(false);
        }
        let Edited { bytes, record } = self.current(data, index, rec);
        let run = runs(&bytes, &record)?.nth(n).ok_or(EditError::NoSuchText)?;
        // Each character apart, so that sequences are cut between them.
        let codes = new
            .chars()
            .map(|c| encode(c, run.wide, encoding).ok_or(EditError::Unencodable(c)))
            .collect::<Result<Vec<_>, _>>()?;
        let (start, end) = (run.range.start as usize, run.range.end as usize);
        let mut out;
        match run.holder {
            Holder::Transparent { length_at } => {
                let length_at = length_at as usize;
                let function = bytes[length_at + 1];
                let mut pieces = vec![Vec::new()];
                for code in codes {
                    let last = pieces.last_mut().expect("never empty");
                    if last.len() + code.len() > MAX_SEQUENCE {
                        pieces.push(code);
                    } else {
                        last.extend(code);
                    }
                }
                out = bytes[..length_at].to_vec();
                let count = pieces.len();
                for (i, piece) in pieces.into_iter().enumerate() {
                    // All but the last chain the next one (p. 36).
                    let function = if i + 1 < count { 0xDB } else { function };
                    out.extend([piece.len() as u8 + 2, function]);
                    out.extend(piece);
                }
            }
            Holder::Free | Holder::Complex => {
                let code = codes.concat();
                if run.holder == Holder::Complex && code.len() != end - start {
                    return Err(EditError::Complex);
                }
                if memmem::find(&code, &ESCAPE).is_some() {
                    return Err(EditError::ControlSequence);
                }
                out = bytes[..start].to_vec();
                out.extend(code);
            }
            Holder::Repeated => return Err(EditError::Repeated),
            Holder::Glyphs => return Err(EditError::Glyphs),
        }
        if fragment.limit == Some(EditError::Undecodable) {
            return Err(EditError::Undecodable);
        }
        out.extend_from_slice(&bytes[end..]);
        let edited = with_lengths(out, &record)?;
        // All the texts as expected, whatever the sequences.
        let read = |bytes: &[u8], record: &Record| -> Result<String, EditError> {
            let single = |b| single_char(b, encoding);
            let mut all = String::new();
            for run in runs(bytes, record)? {
                let raw = &bytes[run.range.start as usize..run.range.end as usize];
                all.extend(text::chars(raw, run.wide, single).map(|(c, _)| c));
            }
            Ok(all)
        };
        let texts = fragments.iter().enumerate();
        let expected = texts.map(|(i, f)| if i == n { new } else { &f.text });
        if read(&edited.bytes, &edited.record)? != expected.collect::<String>() {
            return Err(EditError::Ambiguous);
        }
        self.push(Step::Replace(rec, edited));
        Ok(true)
    }

    /// A record kept that still names a resource, or a medium map, deleted with
    /// `range`.
    pub fn reference_to(
        &self,
        data: &[u8],
        index: &Index,
        range: &Range<RecIdx>,
    ) -> Option<RecIdx> {
        let tree = &index.tree;
        let first = tree.nodes().partition_point(|n| n.begin < range.start);
        let last = tree.nodes().partition_point(|n| n.begin < range.end);
        let names: Vec<_> = (first..last)
            .filter(|&i| {
                let node = &tree.nodes()[i];
                let parent = node.parent.map(|p: NodeId| tree.node(p).id);
                node.id == BMM || node.id == BRS || matches!(parent, Some(BRG | BRS))
            })
            .filter_map(|i| tree.nodes()[i].name)
            .filter_map(|name| {
                let len = name.iter().rposition(|&b| b != 0x40)? + 1;
                Some(memmem::Finder::new(&name[..len]).into_owned())
            })
            .collect();
        if names.is_empty() {
            return None;
        }
        let names_it = |rec: &Record| {
            let bytes = &data[rec.offset as usize..rec.end() as usize];
            names.iter().any(|n| n.find(bytes).is_some())
        };
        let records = index.records.iter().enumerate();
        records
            .filter(|(_, r)| r.id == IMM || REFERENCES.contains(&r.id))
            .filter(|&(i, _)| !range.contains(&(i as RecIdx)) && !self.is_deleted(i as RecIdx))
            .find(|(_, r)| names_it(r))
            .map(|(i, _)| i as RecIdx)
    }

    /// Whether the offsets a document index gives (MO:DCA p. 396) no longer hold.
    pub fn breaks_index(&self, index: &Index) -> bool {
        let tree = &index.tree;
        let in_document = |rec: RecIdx| {
            let node = tree.node_of(rec);
            node.is_some_and(|n| tree.ancestors(n).any(|a| tree.node(a).id == BDT))
        };
        let moves = self.changes().iter().any(|c| match c {
            Change::Deleted(range) => in_document(range.start),
            Change::Edited(rec) => {
                let length = self.replaced[rec].record.length;
                length != index.records[*rec as usize].length && in_document(*rec)
            }
        });
        moves
            && tree
                .nodes()
                .iter()
                .any(|n| n.id == BDI && !self.is_deleted(n.begin))
    }

    /// Starts writing the file with the changes made so far.
    pub fn save(&self, data: &[u8], index: &Index) -> Save {
        let offset = |r: RecIdx| index.records[r as usize].offset;
        let end = |r: RecIdx| index.records[r as usize].end().min(data.len() as u64);
        let mut patches: Vec<_> = self
            .changes()
            .into_iter()
            .map(|c| match c {
                Change::Deleted(r) => (offset(r.start)..end(r.end - 1), Vec::new()),
                Change::Edited(r) => (offset(r)..end(r), self.replaced[&r].bytes.clone()),
            })
            .collect();
        let removed: u64 = patches.iter().map(|(r, _)| r.end - r.start).sum();
        let added: u64 = patches.iter().map(|(_, b)| b.len() as u64).sum();
        patches.reverse();
        Save {
            patches,
            pos: 0,
            progress: Progress {
                done: 0,
                total: data.len() as u64 - removed + added,
            },
            revision: self.revision,
        }
    }
}

/// The file with its changes, being written by budget.
#[derive(Debug)]
pub struct Save {
    /// Ranges of the file and what replaces them, the next one last.
    patches: Vec<(Range<u64>, Vec<u8>)>,
    /// Next byte of the file to copy.
    pos: u64,
    progress: Progress,
    /// The [`Edits::revision`] written.
    pub revision: u64,
}

impl Save {
    pub fn progress(&self) -> Progress {
        self.progress
    }

    /// Writes about `budget` bytes more.
    pub fn advance(
        &mut self,
        data: &[u8],
        budget: usize,
        out: &mut impl Write,
    ) -> io::Result<Progress> {
        let mut left = budget.max(1) as u64;
        loop {
            let next = self.patches.last().map_or(data.len() as u64, |p| p.0.start);
            let stop = next.min(self.pos.saturating_add(left));
            out.write_all(&data[self.pos as usize..stop as usize])?;
            let copied = stop - self.pos;
            self.progress.done += copied;
            left -= copied;
            self.pos = stop;
            if stop < next {
                return Ok(self.progress);
            }
            let Some((range, bytes)) = self.patches.pop() else {
                return Ok(self.progress);
            };
            out.write_all(&bytes)?;
            self.progress.done += bytes.len() as u64;
            left = left.saturating_sub(bytes.len() as u64);
            self.pos = range.end;
        }
    }
}

/// Runs of text of a PTX on its own.
fn runs<'a>(bytes: &'a [u8], record: &Record) -> Result<Runs<'a>, EditError> {
    let content = registry::sf_syntax(record.id).and_then(|s| s.content);
    if record.is_line_data() || content != Some(Content::Ptoca) {
        return Err(EditError::NotText);
    }
    Ok(Runs::new(bytes, SfLayout::compute(bytes, record).0.data))
}

/// Sets the length of the introducer (MO:DCA p. 20), and of the RDW if any, for a
/// record whose data changed.
fn with_lengths(mut bytes: Vec<u8>, record: &Record) -> Result<Edited, EditError> {
    let prefix = usize::from(record.prefix);
    let length = bytes.len() - prefix;
    if length > MAX_LENGTH {
        return Err(EditError::TooLong { length });
    }
    bytes[prefix..prefix + 2].copy_from_slice(&(length as u16).to_be_bytes());
    if prefix > RDW_LEN {
        let total = bytes.len() as u16;
        bytes[..2].copy_from_slice(&total.to_be_bytes());
    }
    let record = Record {
        length: length as u16,
        ..*record
    };
    Ok(Edited { bytes, record })
}

/// Reads a character of one byte so that [`encode`] gives the byte back: bytes
/// above ASCII are taken as Latin-1.
fn single_char(byte: u8, encoding: TextEncoding) -> char {
    match encoding {
        TextEncoding::Ebcdic(cp) | TextEncoding::Any(cp) => cp.char(byte),
        TextEncoding::Ascii | TextEncoding::Utf16 => char::from(byte),
    }
}

fn encode(c: char, wide: bool, encoding: TextEncoding) -> Option<Vec<u8>> {
    if wide {
        let mut units = [0; 2];
        let units = c.encode_utf16(&mut units).iter();
        return Some(units.flat_map(|u| u.to_be_bytes()).collect());
    }
    let byte = match encoding {
        TextEncoding::Ebcdic(cp) | TextEncoding::Any(cp) => cp.encode(c)?,
        TextEncoding::Ascii | TextEncoding::Utf16 => u8::try_from(c).ok()?,
    };
    Some(vec![byte])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ebcdic::CodePage;
    use crate::testutil::{BDT as DOC, BPG, EDT, EPG, NOP, Padding, SfBuilder, ebcdic, rdw};
    use crate::text::tests::{AMI, cs, trn, trn_wide};
    use crate::{AnomalyKind, decode_in, describe};

    const CP: TextEncoding = TextEncoding::Ebcdic(CodePage::Cp500);
    const PTX: [u8; 3] = [0xD3, 0xEE, 0x9B];

    fn saved(edits: &Edits, data: &[u8], index: &Index, budget: usize) -> Vec<u8> {
        let mut save = edits.save(data, index);
        let mut out = Vec::new();
        while !save.advance(data, budget, &mut out).unwrap().is_complete() {}
        assert_eq!(save.progress().done, out.len() as u64);
        out
    }

    /// Sets a fragment of the only record of `data`, returning the new file, checked.
    fn set(
        data: &[u8],
        n: usize,
        text: &str,
        encoding: TextEncoding,
    ) -> Result<Vec<u8>, EditError> {
        let index = Index::build(data);
        let mut edits = Edits::default();
        edits.set_text(data, &index, 0, n, text, encoding)?;
        let out = saved(&edits, data, &index, usize::MAX);
        let index = Index::build(&out);
        assert!(index.anomalies.is_empty(), "{:?}", index.anomalies);
        let decoded = decode_in(&out, &index.records, 0, CodePage::Cp500);
        assert!(decoded.anomalies.is_empty(), "{:?}", decoded.anomalies);
        Ok(out)
    }

    fn shown(data: &[u8]) -> String {
        let index = Index::build(data);
        describe(data, &index.records, 0, CodePage::Cp500, 2000).unwrap_or_default()
    }

    fn ptx(parts: &[Vec<u8>]) -> Vec<u8> {
        SfBuilder::new(PTX).data(&parts.concat()).build()
    }

    #[test]
    fn text_changes_with_its_lengths() {
        let free: Vec<u8> = ebcdic("free").to_vec();
        let data = ptx(&[trn("Total"), cs(AMI, &[0, 9]), free, trn_wide("10 €")]);
        assert_eq!(shown(&data), "Total free    10 €");
        let longer = set(&data, 0, "Grand total", CP).unwrap();
        assert_eq!(shown(&longer), "Grand total free    10 €");
        assert_eq!(longer.len(), data.len() + 6);
        assert_eq!(shown(&set(&data, 1, "x", CP).unwrap()), "Total x10 €");
        assert_eq!(
            shown(&set(&data, 2, "7,5 €", CP).unwrap()),
            "Total free    7,5 €"
        );
        // Emptied, the sequence stays.
        assert_eq!(shown(&set(&data, 0, "", CP).unwrap()), "free    10 €");
        // Same text: nothing to undo.
        let index = Index::build(&data);
        let mut edits = Edits::default();
        assert_eq!(edits.set_text(&data, &index, 0, 0, "Total", CP), Ok(false));
        assert!(edits.is_empty());
    }

    #[test]
    fn extension_and_padding_stay() {
        let data = SfBuilder::new(PTX)
            .extension(&[1, 2])
            .data(&trn("Total"))
            .padding(Padding::Short(4))
            .build();
        let out = set(&data, 0, "Sum", CP).unwrap();
        assert_eq!(shown(&out), "Sum");
        assert_eq!(out.len(), data.len() - 2);
        assert_eq!(out[out.len() - 4..], [0, 0, 0, 4]);
    }

    #[test]
    fn long_text_takes_several_sequences() {
        // Chained to a move, which must still apply after the last piece.
        let mut chained = trn("Total");
        chained[3] = 0xDB;
        let data = ptx(&[chained, vec![4, AMI, 0, 9], trn("end")]);
        assert_eq!(shown(&data), "Total end");
        let long = "0123456789".repeat(60);
        let out = set(&data, 0, &long, CP).unwrap();
        assert_eq!(shown(&out), format!("{long} end"));
        // UTF-16BE, with characters of 4 bytes: never cut.
        let data = ptx(&[trn_wide("Total")]);
        let long = "a😀".repeat(100);
        let out = set(&data, 0, &long, CP).unwrap();
        assert_eq!(shown(&out), long);
        // Alone, a euro sign does not look like UTF-16BE.
        assert_eq!(set(&data, 0, "€", CP), Err(EditError::Ambiguous));
        // Too long for a record.
        let error = set(&data, 0, &"a".repeat(17_000), CP).unwrap_err();
        assert!(matches!(error, EditError::TooLong { .. }));
    }

    #[test]
    fn encodings_are_kept() {
        let data = ptx(&[cs(0xDA, b"caf\xE9")]);
        let out = set(&data, 0, "th\u{e9}s", TextEncoding::Ascii).unwrap();
        assert!(memmem::find(&out, b"th\xE9s").is_some());
        let data = ptx(&[trn("Total")]);
        assert_eq!(set(&data, 0, "10 €", CP), Err(EditError::Unencodable('€')));
    }

    #[test]
    fn what_cannot_be_edited_says_why() {
        let glc = |uct: Vec<u8>| {
            // GLC, GIR, GAR chained, then a UCT over 4 bytes of text.
            let chain = [
                cs(0x6D, &[0, 9, 0, 0, 0, 0, 0, 0]),
                vec![6, 0x8B, 0, 0, 0, 1],
                vec![6, 0x8D, 0, 0, 0, 9],
            ];
            [chain.concat(), uct, vec![0, 0x41, 0, 0x42]].concat()
        };
        let parameters = [1, 0, 0, 4, 0, 0, 0x20, 0x20, 0, 0, 0, 0, 0, 0];
        let chained = [vec![16, 0x6A], parameters.to_vec()].concat();
        let data = ptx(&[glc(chained)]);
        assert_eq!(set(&data, 0, "CD", CP), Err(EditError::Glyphs));
        // On its own, the UCT gives the length of the text.
        let data = ptx(&[cs(0x6A, &parameters), vec![0, 0x41, 0, 0x42]]);
        assert_eq!(set(&data, 0, "CDE", CP), Err(EditError::Complex));
        assert_eq!(shown(&set(&data, 0, "CD", CP).unwrap()), "CD");
        let data = ptx(&[cs(0xEE, &[0, 10, 0x6D])]);
        assert_eq!(set(&data, 0, "-", CP), Err(EditError::Repeated));
        // U+2BD3, outside a TRN, is a control sequence prefix.
        let data = ptx(&[vec![0, 0x41, 0, 0x42]]);
        assert_eq!(
            set(&data, 0, "A\u{2BD3}", CP),
            Err(EditError::ControlSequence)
        );
        let data = SfBuilder::new(NOP).data(&ebcdic("A")).build();
        assert_eq!(set(&data, 0, "B", CP), Err(EditError::NotText));
        assert_eq!(
            set(&ptx(&[trn("A")]), 5, "B", CP),
            Err(EditError::NoSuchText)
        );
    }

    #[test]
    fn rdw_follows_the_record() {
        let mut data = rdw(&ptx(&[trn("Total")]));
        data.extend(rdw(&ebcdic("LINE")));
        data.extend(rdw(&ptx(&[trn("Last")])));
        let index = Index::build_with(&data, crate::Envelope::Rdw);
        let mut edits = Edits::default();
        edits
            .set_text(&data, &index, 0, 0, "Grand total", CP)
            .unwrap();
        edits.set_text(&data, &index, 2, 0, "End", CP).unwrap();
        let out = saved(&edits, &data, &index, 7);
        assert_eq!(crate::envelope::detect(&out), crate::Envelope::Rdw);
        let copy = Index::build(&out);
        assert!(copy.anomalies.is_empty(), "{:?}", copy.anomalies);
        assert_eq!(copy.records.len(), 3);
        assert_eq!(shown(&out), "Grand total");
    }

    fn document() -> Vec<u8> {
        let mut data = SfBuilder::new(DOC).data(&ebcdic("DOC")).build();
        for page in ["P1", "P2"] {
            data.extend(SfBuilder::new(BPG).data(&ebcdic(page)).build());
            data.extend(ptx(&[trn(page)]));
            data.extend(SfBuilder::new(EPG).data(&ebcdic(page)).build());
        }
        data.extend(SfBuilder::new(EDT).data(&ebcdic("DOC")).build());
        data
    }

    #[test]
    fn deleting_and_undoing() {
        let data = document();
        let index = Index::build(&data);
        let mut edits = Edits::default();
        assert!(!edits.is_unsaved());
        assert_eq!(saved(&edits, &data, &index, 5), data);
        // A record alone; a Begin or an End with all it delimits.
        assert_eq!(edits.deletion(&index, 2), Ok(2..3));
        assert_eq!(edits.deletion(&index, 1), Ok(1..4));
        assert_eq!(edits.deletion(&index, 6), Ok(4..7));
        edits.set_text(&data, &index, 2, 0, "One", CP).unwrap();
        edits.delete(2..3);
        edits.set_text(&data, &index, 5, 0, "Two", CP).unwrap();
        assert_eq!(edits.changes(), [Change::Deleted(2..3), Change::Edited(5)]);
        assert_eq!(edits.deletion(&index, 2), Err(EditError::Deleted));
        assert_eq!(
            edits.fragments(&data, &index, 2, CP),
            Err(EditError::Deleted)
        );
        edits.delete(1..4);
        assert_eq!(edits.changes()[0], Change::Deleted(1..4));
        assert!(edits.is_deleted(3) && !edits.is_deleted(4));
        for budget in [1, 30, usize::MAX] {
            let copy = saved(&edits, &data, &index, budget);
            let copy = (Index::build(&copy), copy);
            assert!(copy.0.anomalies.is_empty());
            assert_eq!(copy.0.records.len(), 5);
            let text = describe(&copy.1, &copy.0.records, 2, CodePage::Cp500, 9);
            assert_eq!(text.as_deref(), Some("Two"));
        }
        // Back, step by step, to the file as it is.
        let revision = edits.save(&data, &index).revision;
        edits.mark_saved(revision);
        assert!(!edits.is_unsaved());
        assert_eq!(edits.undo(), Some(1));
        assert!(edits.is_unsaved());
        assert_eq!(edits.undo(), Some(5));
        assert_eq!(edits.undo(), Some(2));
        assert!(!edits.is_deleted(2) && edits.edited(2).is_some());
        assert_eq!(edits.undo(), Some(2));
        assert_eq!(edits.undo(), None);
        assert!(edits.is_empty() && !edits.is_unsaved());
        assert_eq!(saved(&edits, &data, &index, 100), data);
    }

    #[test]
    fn missing_end_deletes_up_to_where_it_is_seen() {
        let mut data = SfBuilder::new(BPG).data(&ebcdic("P1")).build();
        data.extend(ptx(&[trn("one")]));
        data.extend(SfBuilder::new(BPG).data(&ebcdic("P2")).build());
        data.extend(SfBuilder::new(EPG).data(&ebcdic("P2")).build());
        let index = Index::build(&data);
        assert!(matches!(
            index.anomalies[0].kind,
            AnomalyKind::MissingEnd { .. }
        ));
        let edits = Edits::default();
        assert_eq!(edits.deletion(&index, 0), Ok(0..2));
        // The last record of a page without End is not its End.
        assert_eq!(edits.deletion(&index, 1), Ok(1..2));
    }
}
