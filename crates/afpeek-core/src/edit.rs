//! Pending changes: records replaced or deleted, laid over the file, which is
//! never modified, until [`Save`] writes the result elsewhere.

use std::{
    collections::BTreeMap,
    fmt,
    io::{self, Write},
    ops::Range,
};

use memchr::memmem;

use crate::decode::{Part, PartDef, Role, Value, decode_in};
use crate::ebcdic::CodePage;
use crate::envelope::RDW_LEN;
use crate::index::{Index, Progress, Record};
use crate::introducer::{CARRIAGE_CONTROL, INTRODUCER_LEN, SfId, SfLayout};
use crate::registry::{
    self, SfType, SpecDoc,
    syntax::{BitDef, Content, FieldDef, FieldType, GroupDef, GroupLength, Len, Tail},
};
use crate::search::TextEncoding;
use crate::summary::REFERENCES;
use crate::text::{self, ESCAPE, Holder, Runs};
use crate::tree::{NodeId, RecIdx};

mod add;

pub use add::{Addition, Expected};

const NOP: SfId = SfId([0xD3, 0xEE, 0xEE]);
const BDT: SfId = SfId([0xD3, 0xA8, 0xA8]);
const BDI: SfId = SfId([0xD3, 0xA8, 0xA7]);
const BMM: SfId = SfId([0xD3, 0xA8, 0xCC]);
const BRG: SfId = SfId([0xD3, 0xA8, 0xC6]);
const BRS: SfId = SfId([0xD3, 0xA8, 0xCE]);
const IMM: SfId = SfId([0xD3, 0xAB, 0xCC]);

/// Records added are numbered from here, those of the file below.
const ADDED: RecIdx = 1 << 31;

/// Most data a structured field holds: lengths go up to 32,767 (MO:DCA p. 20).
const MAX_LENGTH: usize = 32_767;
/// Bytes read around a record changed to decode it.
const MAX_CONTEXT: u64 = 256 << 10;
/// First byte of every structured field ID.
const SF_CLASS: u8 = 0xD3;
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
    /// Bytes set from the record itself: its prefix and its length.
    Computed,
    /// The record would no longer be recognized as what it is.
    Unrecognizable,
    /// A length, which follows what it counts.
    Length,
    /// A field saying what the rest is: another value would make it misread.
    Identifier,
    /// No field here, or one without a typed value: only its bytes can change.
    Untyped,
    /// The value does not fit in its field.
    OutOfRange {
        min: i128,
        max: i128,
    },
    /// More bytes than the field holds.
    TextTooLong {
        max: usize,
    },
    /// What holds the field has a fixed size, or a length that cannot follow.
    FixedSize,
    /// The record takes no triplet or group here.
    NothingToAdd,
    /// Neither a triplet nor a repeating group.
    NothingToRemove,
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
            EditError::Computed => write!(f, "prefix and length are set from the record"),
            EditError::Unrecognizable => write!(f, "the record would no longer be recognized"),
            EditError::Length => write!(f, "a length, set from what it counts"),
            EditError::Identifier => write!(f, "this field says what the rest is"),
            EditError::Untyped => write!(f, "no typed value here"),
            EditError::OutOfRange { min, max } => write!(f, "from {min} to {max}"),
            EditError::TextTooLong { max } => write!(f, "{max} bytes at most"),
            EditError::FixedSize => write!(f, "what holds this field cannot change size"),
            EditError::NothingToAdd => write!(f, "nothing can be added here"),
            EditError::NothingToRemove => write!(f, "neither a triplet nor a repeating group"),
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

impl Edited {
    fn check(&self, at: usize) -> Result<(), EditError> {
        let prefix = usize::from(self.record.prefix);
        // SFLength, its first two bytes.
        let computed = prefix + if self.record.is_line_data() { 0 } else { 2 };
        if at < computed || at >= self.bytes.len() {
            return Err(EditError::Computed);
        }
        Ok(())
    }

    /// Takes `bytes` if they still make a record of the same kind.
    fn set(&mut self, bytes: Vec<u8>) -> Result<(), EditError> {
        let edited = with_lengths(bytes, &self.record)?;
        let body = &edited.bytes[usize::from(self.record.prefix)..];
        let recognized = match self.record.is_line_data() {
            // A line starting as a structured field would be read as one.
            true => body.first() != Some(&CARRIAGE_CONTROL),
            false => body.get(2) == Some(&SF_CLASS),
        };
        if !recognized {
            return Err(EditError::Unrecognizable);
        }
        *self = edited;
        Ok(())
    }

    /// Replaces the byte at `at`. Lengths held by the data, such as that of a
    /// triplet, are left as they are: decoding tells when they no longer fit.
    pub fn set_byte(&mut self, at: usize, byte: u8) -> Result<(), EditError> {
        self.check(at)?;
        let mut bytes = self.bytes.clone();
        bytes[at] = byte;
        self.set(bytes)
    }

    /// Inserts a byte before the one at `at`, or at the end; the record's length
    /// follows.
    pub fn insert(&mut self, at: usize, byte: u8) -> Result<(), EditError> {
        if at < self.data_start() || at > self.bytes.len() {
            return Err(EditError::Computed);
        }
        let mut bytes = self.bytes.clone();
        bytes.insert(at, byte);
        self.set(bytes)
    }

    /// Removes the byte at `at`; the record's length follows.
    pub fn remove(&mut self, at: usize) -> Result<(), EditError> {
        if at < self.data_start() || at >= self.bytes.len() {
            return Err(EditError::Computed);
        }
        let mut bytes = self.bytes.clone();
        bytes.remove(at);
        self.set(bytes)
    }

    /// After the introducer, whose size is fixed.
    fn data_start(&self) -> usize {
        let introducer = match self.record.is_line_data() {
            true => 0,
            false => INTRODUCER_LEN,
        };
        usize::from(self.record.prefix) + introducer
    }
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

/// A field to be changed, with what its definition allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub def: &'static FieldDef,
    pub value: FieldValue,
    pub kind: FieldKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldKind {
    /// Up to `max` bytes, padded with spaces if `fixed`.
    Text {
        max: usize,
        fixed: bool,
    },
    Number {
        min: i128,
        max: i128,
    },
    /// One of the documented codes, if any, or another of `size` bytes.
    Code {
        codes: &'static [(u32, &'static str)],
        size: usize,
    },
    Bits {
        bits: &'static [BitDef],
        size: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldValue {
    Text(String),
    Number(i128),
    /// A code or bits.
    Raw(u32),
}

#[derive(Debug, Clone)]
enum Step {
    Delete(Range<RecIdx>),
    /// Several records when they change together.
    Replace(Vec<(RecIdx, Edited)>),
    /// Gives back deleted records, with the changes they had.
    Restore(Range<RecIdx>),
    /// Gives a record back as it is in the file, or as it was added.
    Revert(RecIdx),
    /// Adds records before one of the file, `at` among those added there.
    Insert {
        before: RecIdx,
        at: usize,
        records: Vec<Edited>,
    },
    /// Takes out some of those added there.
    Remove {
        before: RecIdx,
        range: Range<usize>,
    },
}

/// A pending change, for a summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Deleted(Range<RecIdx>),
    Edited(RecIdx),
    Added(RecIdx),
}

/// Pending changes, undone one by one.
#[derive(Debug, Default)]
pub struct Edits {
    steps: Vec<Step>,
    /// Result of the steps: disjoint, in file order.
    deleted: Vec<Range<RecIdx>>,
    replaced: BTreeMap<RecIdx, Edited>,
    /// Deletions one by one: records added inside an element go with it.
    elements: Vec<Range<RecIdx>>,
    /// Records added, by number from [`ADDED`], as they were then.
    added: Vec<Edited>,
    /// Those still there, before which record of the file.
    placed: BTreeMap<RecIdx, Vec<RecIdx>>,
    /// Counts changes and undos, to know what was saved.
    revision: u64,
    saved: u64,
}

impl Edits {
    /// Differences with the file: deletions, and records changed.
    pub fn len(&self) -> usize {
        self.changes().len()
    }

    pub fn is_empty(&self) -> bool {
        self.deleted.is_empty() && self.replaced.is_empty() && self.placed.is_empty()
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
        if self.is_added(rec) {
            let before = self.placed.iter().find(|(_, p)| p.contains(&rec));
            return before.is_none_or(|(&b, _)| self.is_inside_deleted(b));
        }
        let i = self.deleted.partition_point(|r| r.end <= rec);
        self.deleted.get(i).is_some_and(|r| r.contains(&rec))
    }

    /// Whether what is added before `rec` is in an element deleted.
    fn is_inside_deleted(&self, rec: RecIdx) -> bool {
        self.elements.iter().any(|r| r.start < rec && rec < r.end)
    }

    /// Whether `rec` was added, and is not a record of the file.
    pub fn is_added(&self, rec: RecIdx) -> bool {
        rec >= ADDED
    }

    /// `rec` itself, or for one added, the record of the file it comes after.
    pub fn anchor(&self, rec: RecIdx) -> RecIdx {
        if !self.is_added(rec) {
            return rec;
        }
        // Taken out since, perhaps: the steps tell where it was.
        let mut next = ADDED;
        let inserted = self.steps.iter().find_map(|s| match s {
            Step::Insert {
                before, records, ..
            } => {
                next += records.len() as RecIdx;
                (rec < next).then_some(*before)
            }
            _ => None,
        });
        inserted.unwrap_or(0).saturating_sub(1)
    }

    /// Records added and kept, with the one of the file they come before, in order.
    pub fn additions_by_place(&self) -> impl Iterator<Item = (RecIdx, RecIdx)> + '_ {
        let placed = self.placed.iter();
        placed.flat_map(|(&before, added)| added.iter().map(move |&rec| (before, rec)))
    }

    /// The record as changed or added, if it was.
    pub fn edited(&self, rec: RecIdx) -> Option<&Edited> {
        let added = || self.added.get(rec.checked_sub(ADDED)? as usize);
        self.replaced.get(&rec).or_else(added)
    }

    /// The record as it is now, where it is in the file, or where it will be.
    pub fn shown(&self, index: &Index, rec: RecIdx) -> Record {
        let offset = match self.is_added(rec) {
            true => {
                let mut places = self.additions_by_place();
                let before = places.find(|p| p.1 == rec).map_or(0, |p| p.0);
                insertion_offset(index, before)
            }
            false => index.records[rec as usize].offset,
        };
        let record = self.edited(rec).map(|e| e.record);
        Record {
            offset,
            ..record.unwrap_or_else(|| index.records[rec as usize])
        }
    }

    /// What differs from the file, in file order.
    pub fn changes(&self) -> Vec<Change> {
        let deleted = self.deleted.iter().cloned().map(Change::Deleted);
        let edited = self.replaced.keys().copied().filter(|&r| r < ADDED);
        let edited = edited.filter(|&r| !self.is_deleted(r)).map(Change::Edited);
        let of_file = deleted.chain(edited).map(|c| match c {
            Change::Deleted(ref r) => (r.start, 1, c),
            Change::Edited(r) | Change::Added(r) => (r, 1, c),
        });
        let added = self.additions_by_place();
        let added = added.filter(|&(before, _)| !self.is_inside_deleted(before));
        let added = added.map(|(before, rec)| (before, 0, Change::Added(rec)));
        let mut changes: Vec<_> = of_file.chain(added).collect();
        changes.sort_by_key(|&(place, rank, _)| (place, rank));
        changes.into_iter().map(|(_, _, c)| c).collect()
    }

    fn push(&mut self, step: Step) {
        self.apply(&step);
        self.steps.push(step);
        self.revision += 1;
    }

    fn apply(&mut self, step: &Step) {
        match step {
            Step::Replace(records) => self.replaced.extend(records.iter().cloned()),
            Step::Insert {
                before,
                at,
                records,
            } => {
                let first = ADDED | self.added.len() as RecIdx;
                let new = first..first + records.len() as RecIdx;
                self.added.extend(records.iter().cloned());
                let placed = self.placed.entry(*before).or_default();
                placed.splice(at..at, new);
            }
            Step::Remove { before, range } => {
                if let Some(placed) = self.placed.get_mut(before) {
                    placed.drain(range.clone());
                    if placed.is_empty() {
                        self.placed.remove(before);
                    }
                }
            }
            Step::Delete(range) => {
                let mut range = range.clone();
                self.elements.push(range.clone());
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
            Step::Restore(range) => {
                let inside = |r: &Range<RecIdx>| range.start <= r.start && r.end <= range.end;
                self.elements.retain(|r| !inside(r));
                let left = |r: &Range<RecIdx>| r.start..r.end.min(range.start);
                let right = |r: &Range<RecIdx>| r.start.max(range.end)..r.end;
                let parts = self.deleted.iter().flat_map(|r| [left(r), right(r)]);
                self.deleted = parts.filter(|r| !r.is_empty()).collect();
            }
            Step::Revert(rec) => {
                self.replaced.remove(rec);
            }
        }
    }

    /// Undoes the last change, returning the first record it was about.
    pub fn undo(&mut self) -> Option<RecIdx> {
        let last = self.steps.pop()?;
        self.revision += 1;
        self.deleted.clear();
        self.replaced.clear();
        self.elements.clear();
        self.placed.clear();
        self.added.clear();
        for step in std::mem::take(&mut self.steps) {
            self.apply(&step);
            self.steps.push(step);
        }
        Some(match last {
            Step::Delete(range) | Step::Restore(range) => range.start,
            Step::Replace(records) => records.first()?.0,
            Step::Revert(rec) => rec,
            // The record it was after, if any.
            Step::Insert { before, .. } | Step::Remove { before, .. } => before.saturating_sub(1),
        })
    }

    /// Takes back what was done to `rec`, whatever was done since: its deletion,
    /// with all that was deleted along, else its changes. Returns the records given
    /// back, `None` if it is as in the file. Can be undone too.
    pub fn restore(&mut self, rec: RecIdx) -> Option<Range<RecIdx>> {
        if rec < ADDED && self.is_deleted(rec) {
            let range = self.steps.iter().rev().find_map(|s| match s {
                Step::Delete(range) if range.contains(&rec) => Some(range.clone()),
                _ => None,
            })?;
            self.push(Step::Restore(range.clone()));
            return Some(range);
        }
        self.replaced.get(&rec)?;
        self.push(Step::Revert(rec));
        Some(rec..rec + 1)
    }

    /// The record as it is now, to be changed byte by byte then given to
    /// [`replace`](Self::replace).
    pub fn record(&self, data: &[u8], index: &Index, rec: RecIdx) -> Result<Edited, EditError> {
        match self.is_deleted(rec) {
            true => Err(EditError::Deleted),
            false => Ok(self.current(data, index, rec)),
        }
    }

    /// Returns whether anything changed.
    pub fn replace(&mut self, data: &[u8], index: &Index, rec: RecIdx, edited: Edited) -> bool {
        let changed = self.current(data, index, rec) != edited;
        if changed {
            self.push(Step::Replace(vec![(rec, edited)]));
        }
        changed
    }

    /// Bytes and records to decode `edited`, standing for `rec`, and its position
    /// among them: alone, or with the records of its object when decoding needs
    /// them, as changed too.
    pub fn in_context(
        &self,
        data: &[u8],
        index: &Index,
        rec: RecIdx,
        edited: &Edited,
    ) -> (Vec<u8>, Vec<Record>, usize) {
        let syntax = registry::sf_syntax(edited.record.id);
        let needed = syntax.is_some_and(|s| {
            matches!(s.tail, Tail::Controlled(_)) || s.content.is_some_and(|c| c != Content::Ptoca)
        });
        if self.is_added(rec) {
            return (edited.bytes.clone(), vec![edited.record], 0);
        }
        let (mut first, mut end) = (rec, rec + 1);
        if needed {
            let id = |r: RecIdx| index.records[r as usize].id;
            let mut left = MAX_CONTEXT;
            let mut take = |r: RecIdx| {
                let span = index.records[r as usize].span();
                let fits = span <= left;
                left = left.saturating_sub(span);
                fits
            };
            // Back to the Begin, and on through the data it is part of.
            while first > 0 && SfType::of(id(first)) != SfType::Begin && take(first - 1) {
                first -= 1;
            }
            while (end as usize) < index.records.len() && id(end) == id(rec) && take(end) {
                end += 1;
            }
        }
        let (mut bytes, mut records, mut at) = (Vec::new(), Vec::new(), 0);
        for r in first..end {
            if r != rec && self.is_deleted(r) {
                continue;
            }
            let part = match r == rec {
                true => edited.clone(),
                false => self.current(data, index, r),
            };
            if r == rec {
                at = records.len();
            }
            records.push(Record {
                offset: bytes.len() as u64,
                ..part.record
            });
            bytes.extend(part.bytes);
        }
        (bytes, records, at)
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
        self.push(Step::Replace(vec![(rec, edited)]));
        Ok(true)
    }

    /// Part `n` of a record, counted as in [`Decoded::flatten`], if its value can be
    /// changed.
    pub fn field(
        &self,
        data: &[u8],
        index: &Index,
        rec: RecIdx,
        n: usize,
        cp: CodePage,
    ) -> Result<Field, EditError> {
        let edited = self.record(data, index, rec)?;
        let (bytes, records, at) = self.in_context(data, index, rec, &edited);
        let decoded = decode_in(&bytes, &records, at, cp);
        let flat = decoded.flatten();
        let &(_, part) = flat.get(n).ok_or(EditError::Untyped)?;
        typed(&bytes, part, ancestors(&flat, n), cp)
    }

    /// Changes the value of part `n`, with the lengths of what holds it: triplet,
    /// repeating group, PTOCA control sequence, record. The name of a Begin and
    /// that of its End change together, as they must match (MO:DCA p. 34). Returns
    /// whether anything changed.
    #[allow(clippy::too_many_arguments)]
    pub fn set_field(
        &mut self,
        data: &[u8],
        index: &Index,
        rec: RecIdx,
        n: usize,
        value: &FieldValue,
        cp: CodePage,
    ) -> Result<bool, EditError> {
        let edited = self.record(data, index, rec)?;
        let (bytes, records, at) = self.in_context(data, index, rec, &edited);
        let decoded = decode_in(&bytes, &records, at, cp);
        let flat = decoded.flatten();
        let &(_, part) = flat.get(n).ok_or(EditError::Untyped)?;
        let held_by = ancestors(&flat, n);
        let field = typed(&bytes, part, held_by.clone(), cp)?;
        if field.value == *value {
            return Ok(false);
        }
        let old = &bytes[part.range.start as usize..part.range.end as usize];
        let new = field_bytes(&field, value, old, &part.value, cp)?;

        // In the record rather than in what surrounds it.
        let base = records[at].offset;
        let place = |offset: u64| (offset - base) as usize;
        let mut out = edited.bytes.clone();
        let delta = new.len() as i64 - old.len() as i64;
        if delta != 0 {
            // Its length is in a field beside it (MO:DCA p. 495).
            if field.def.name == "AltText" {
                return Err(EditError::FixedSize);
            }
            for holder in &held_by {
                let Some((length_at, size, max)) = length_of(holder, edited.record.id)? else {
                    continue;
                };
                let length_at = place(length_at);
                let length = &mut out[length_at..length_at + size];
                let now = length.iter().fold(0, |n, &b| n << 8 | i64::from(b)) + delta;
                if now > max {
                    let room = new.len() as i64 - (now - max);
                    let max = usize::try_from(room).unwrap_or(0);
                    return Err(EditError::TextTooLong { max });
                }
                length.copy_from_slice(&now.to_be_bytes()[8 - size..]);
            }
        }
        out.splice(
            place(part.range.start)..place(part.range.end),
            new.iter().copied(),
        );
        let changed = with_lengths(out, &edited.record)?;

        // Read again: the encoding of text is told from its bytes.
        let (bytes, records, at) = self.in_context(data, index, rec, &changed);
        let again = decode_in(&bytes, &records, at, cp);
        let flat = again.flatten();
        let read = flat
            .get(n)
            .map(|&(_, p)| typed(&bytes, p, ancestors(&flat, n), cp));
        let same = match (read, value) {
            (Some(Ok(read)), FieldValue::Text(text)) => {
                read.value == FieldValue::Text(text.trim_end().to_owned())
            }
            (Some(Ok(read)), value) => read.value == *value,
            _ => false,
        };
        if !same {
            return Err(EditError::Ambiguous);
        }
        let mut step = vec![(rec, changed)];
        step.extend(self.partner(data, index, rec, &step[0].1));
        self.push(Step::Replace(step));
        Ok(true)
    }

    /// The other end of an element, renamed as `changed` if it had the same name.
    fn partner(
        &self,
        data: &[u8],
        index: &Index,
        rec: RecIdx,
        changed: &Edited,
    ) -> Option<(RecIdx, Edited)> {
        let other = if self.is_added(rec) {
            let placed = self.placed.values().find(|p| p.contains(&rec))?;
            let element = self.element_added(placed, rec)?;
            let ends = [placed[element.start], placed[element.end - 1]];
            *ends.iter().find(|&&r| r != rec)?
        } else {
            let node = index.tree.node(index.tree.node_of(rec)?);
            match node.last.filter(|_| node.has_end)? {
                last if node.begin == rec => last,
                last if last == rec => node.begin,
                _ => return None,
            }
        };
        if self.is_deleted(other) {
            return None;
        }
        let name_at = |e: &Edited| {
            let start = SfLayout::compute(&e.bytes, &e.record).0.data.start as usize;
            (start + 8 <= e.bytes.len()).then_some(start..start + 8)
        };
        let before = self.current(data, index, rec);
        let mut edited = self.current(data, index, other);
        let (old, new) = (name_at(&before)?, name_at(changed)?);
        let there = name_at(&edited)?;
        if before.bytes[old.clone()] == changed.bytes[new.clone()]
            || before.bytes[old] != edited.bytes[there.clone()]
        {
            return None;
        }
        edited.bytes[there].copy_from_slice(&changed.bytes[new]);
        Some((other, edited))
    }

    /// Token name of a node, as changed.
    pub fn name(&self, data: &[u8], index: &Index, node: NodeId) -> Option<[u8; 8]> {
        let node = index.tree.node(node);
        if self.edited(node.begin).is_none() {
            return node.name;
        }
        let e = self.current(data, index, node.begin);
        let start = SfLayout::compute(&e.bytes, &e.record).0.data.start as usize;
        e.bytes.get(start..start + 8)?.try_into().ok()
    }

    /// A record kept that still names a resource, or a medium map, which begins in
    /// `range`: when it is deleted, or renamed. Names are those of the file.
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
        let names_it = |i: usize, rec: &Record| {
            let bytes = match self.edited(i as RecIdx) {
                Some(edited) => &edited.bytes[..],
                None => &data[rec.offset as usize..rec.end() as usize],
            };
            names.iter().any(|n| n.find(bytes).is_some())
        };
        let records = index.records.iter().enumerate();
        records
            .filter(|(_, r)| r.id == IMM || REFERENCES.contains(&r.id))
            .filter(|&(i, _)| !range.contains(&(i as RecIdx)) && !self.is_deleted(i as RecIdx))
            .find(|&(i, r)| names_it(i, r))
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
            Change::Added(rec) => {
                let mut places = self.additions_by_place();
                let before = places.find(|p| p.1 == *rec).map_or(0, |p| p.0);
                before > 0 && in_document(before - 1)
            }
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
        // Records deleted one by one around one added there: in as many ranges.
        let split =
            |c: Change| match c {
                Change::Deleted(range) => {
                    let mut cuts = vec![range.start];
                    let added = self.placed.keys().copied();
                    cuts.extend(added.filter(|&b| {
                        range.start < b && b < range.end && !self.is_inside_deleted(b)
                    }));
                    cuts.push(range.end);
                    let parts = cuts.windows(2).map(|w| Change::Deleted(w[0]..w[1]));
                    parts.collect()
                }
                c => vec![c],
            };
        let mut patches: Vec<_> = self
            .changes()
            .into_iter()
            .flat_map(split)
            .map(|c| match c {
                Change::Deleted(r) => (offset(r.start)..end(r.end - 1), Vec::new()),
                Change::Edited(r) => (offset(r)..end(r), self.replaced[&r].bytes.clone()),
                Change::Added(r) => {
                    let at = self.shown(index, r).offset;
                    let bytes = self.edited(r).map(|e| e.bytes.clone());
                    (at..at, bytes.unwrap_or_default())
                }
            })
            .collect();
        // Right after the record before: before bytes that are in none.
        patches.sort_by_key(|(range, _)| (range.start, range.end));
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

/// Where records added before `before` go: at the end of the one that precedes.
fn insertion_offset(index: &Index, before: RecIdx) -> u64 {
    match before.checked_sub(1) {
        Some(last) => index.records[last as usize].end(),
        None => index.records.first().map_or(0, |r| r.offset),
    }
}

/// What holds part `n`, innermost first.
fn ancestors<'a>(flat: &[(usize, &'a Part)], n: usize) -> Vec<&'a Part> {
    let mut depth = flat[n].0;
    let mut out = Vec::new();
    for &(d, part) in flat[..n].iter().rev() {
        if d < depth {
            depth = d;
            out.push(part);
        }
    }
    out
}

/// Where the length of `holder` is, its size and its maximum; `None` if it has none,
/// as the data of a record holding control sequences.
fn length_of(holder: &Part, id: SfId) -> Result<Option<(u64, usize, i64)>, EditError> {
    let first = holder.range.start;
    match (holder.role, holder.def) {
        // MO:DCA p. 360.
        (Role::Triplet, _) => Ok(Some((first, 1, 254))),
        (Role::Group, _) => match registry::sf_syntax(id).map(|s| &s.tail) {
            Some(Tail::Groups(GroupDef {
                length: GroupLength::Leading(size),
                ..
            })) => {
                let size = usize::from(*size);
                Ok(Some((first, size, (1 << (8 * size)) - 1)))
            }
            _ => Err(EditError::FixedSize),
        },
        (Role::Sequence, PartDef::Sequence(def)) if def.spec.doc == SpecDoc::Ptoca => {
            let length = holder.children.iter().find(|p| p.label == "LENGTH");
            let length = length.ok_or(EditError::FixedSize)?;
            Ok(Some((length.range.start, 1, 255)))
        }
        (Role::Field, _) => Ok(None),
        _ => Err(EditError::FixedSize),
    }
}

/// Fields counting bytes, set when what they count changes.
static LENGTHS: &[&str] = &[
    "Tlength",
    "RGLength",
    "RGLgth",
    "LENGTH",
    "SEGL",
    "CTLNGTH",
    "AltTxtLen",
];
/// Fields naming a kind of triplet, control sequence or order.
static IDENTIFIERS: &[&str] = &["Tid", "PREFIX", "CLASS", "TYPE", "CODE", "Keyword"];

/// The value of a part and what it can be, if it is a field with a type.
fn typed(bytes: &[u8], part: &Part, held_by: Vec<&Part>, cp: CodePage) -> Result<Field, EditError> {
    let outer = held_by.last().copied().unwrap_or(part);
    if matches!(
        outer.role,
        Role::Prefix | Role::Introducer | Role::Extension | Role::Padding
    ) {
        return Err(EditError::Untyped);
    }
    let PartDef::Field(def) = part.def else {
        return Err(EditError::Untyped);
    };
    if LENGTHS.contains(&def.name) {
        return Err(EditError::Length);
    }
    if IDENTIFIERS.contains(&def.name) {
        return Err(EditError::Identifier);
    }
    let size = part.len() as usize;
    let (value, kind) = match (&part.value, &def.ty) {
        (Value::Text(text), _) => {
            let raw = &bytes[part.range.start as usize..part.range.end as usize];
            // Control characters would be lost: the new text replaces them all.
            let shown = match encoding_of(raw, text, cp) {
                Some(_) => text.clone(),
                None => String::new(),
            };
            let fixed = matches!(def.len, Len::Fixed(_));
            let max = if fixed { size } else { MAX_LENGTH };
            (FieldValue::Text(shown), FieldKind::Text { max, fixed })
        }
        (Value::Unsigned(v), _) => {
            let max = (1i128 << (8 * size)) - 1;
            (
                FieldValue::Number((*v).into()),
                FieldKind::Number { min: 0, max },
            )
        }
        (Value::Signed(v), _) => {
            let half = 1i128 << (8 * size - 1);
            let kind = FieldKind::Number {
                min: -half,
                max: half - 1,
            };
            (FieldValue::Number((*v).into()), kind)
        }
        (Value::Code { raw, .. }, FieldType::Code(codes)) => {
            (FieldValue::Raw(*raw), FieldKind::Code { codes, size })
        }
        (Value::Bits { raw, .. }, FieldType::Bits(bits)) => {
            (FieldValue::Raw(*raw), FieldKind::Bits { bits, size })
        }
        _ => return Err(EditError::Untyped),
    };
    Ok(Field { def, value, kind })
}

/// The encoding in which `raw` reads as `text`, as decoding found; `None` if it
/// holds control characters, shown as dots.
fn encoding_of(raw: &[u8], text: &str, cp: CodePage) -> Option<TextEncoding> {
    let plain = |encoding: TextEncoding| {
        let wide = encoding == TextEncoding::Utf16;
        let chars = text::chars(raw, wide, |b| single_char(b, encoding)).map(|(c, _)| c);
        chars.collect::<String>().trim_end() == text.trim_end()
    };
    let wide = text::is_wide(raw, false).then_some(TextEncoding::Utf16);
    let single = [TextEncoding::Ebcdic(cp), TextEncoding::Ascii];
    wide.into_iter().chain(single).find(|&e| plain(e))
}

/// The bytes of a new value, in place of `old` which read as `shown`.
fn field_bytes(
    field: &Field,
    value: &FieldValue,
    old: &[u8],
    shown: &Value,
    cp: CodePage,
) -> Result<Vec<u8>, EditError> {
    let sized = |n: i128, size: usize| n.to_be_bytes()[16 - size..].to_vec();
    match (&field.kind, value) {
        (&FieldKind::Text { max, fixed }, FieldValue::Text(text)) => {
            let encoding = match shown {
                Value::Text(shown) => encoding_of(old, shown, cp),
                _ => None,
            };
            let encoding = encoding.unwrap_or(TextEncoding::Ebcdic(cp));
            let wide = encoding == TextEncoding::Utf16;
            let code = |c| encode(c, wide, encoding).ok_or(EditError::Unencodable(c));
            let mut out = Vec::new();
            for c in text.trim_end().chars() {
                out.extend(code(c)?);
            }
            if out.len() > max {
                return Err(EditError::TextTooLong { max });
            }
            let space = code(' ')?;
            while fixed && out.len() + space.len() <= max {
                out.extend(&space);
            }
            Ok(out)
        }
        (&FieldKind::Number { min, max }, &FieldValue::Number(n)) => {
            if n < min || n > max {
                return Err(EditError::OutOfRange { min, max });
            }
            Ok(sized(n, old.len()))
        }
        (&FieldKind::Code { size, .. } | &FieldKind::Bits { size, .. }, &FieldValue::Raw(raw)) => {
            let max = (1i128 << (8 * size)) - 1;
            if i128::from(raw) > max {
                return Err(EditError::OutOfRange { min: 0, max });
            }
            Ok(sized(raw.into(), size))
        }
        _ => Err(EditError::Untyped),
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

/// Sets the length of the introducer (MO:DCA p. 20), and of the RDW if any, and
/// reads the rest of the introducer, for a record whose bytes changed.
fn with_lengths(mut bytes: Vec<u8>, record: &Record) -> Result<Edited, EditError> {
    let prefix = usize::from(record.prefix);
    let length = bytes.len() - prefix;
    if length > MAX_LENGTH {
        return Err(EditError::TooLong { length });
    }
    if prefix >= RDW_LEN {
        let total = bytes.len() as u16;
        bytes[..2].copy_from_slice(&total.to_be_bytes());
    }
    let mut record = Record {
        length: length as u16,
        ..*record
    };
    if !record.is_line_data() {
        bytes[prefix..prefix + 2].copy_from_slice(&(length as u16).to_be_bytes());
        let introducer = &bytes[prefix..];
        record.id = SfId([introducer[2], introducer[3], introducer[4]]);
        record.flags = introducer[5];
    }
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
    use crate::testutil::{BDT as DOC, BPG, EDT, EPG, NOP, Padding, SfBuilder, ebcdic, rdw};
    use crate::text::tests::{AMI, cs, trn, trn_wide};
    use crate::{AnomalyKind, describe};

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
    fn one_change_is_taken_back() {
        let data = document();
        let index = Index::build(&data);
        let mut edits = Edits::default();
        edits.set_text(&data, &index, 2, 0, "One", CP).unwrap();
        edits.delete(1..4);
        edits.set_text(&data, &index, 5, 0, "Two", CP).unwrap();
        edits.delete(7..8);
        assert_eq!(edits.len(), 3);
        // Any record of the page brings it all back, with its text as changed.
        assert_eq!(edits.restore(3), Some(1..4));
        assert_eq!(
            edits.changes(),
            [Change::Edited(2), Change::Edited(5), Change::Deleted(7..8)]
        );
        assert_eq!(edits.restore(2), Some(2..3));
        assert_eq!(edits.restore(2), None, "as in the file");
        assert_eq!(edits.changes(), [Change::Edited(5), Change::Deleted(7..8)]);
        // Undone like any other step.
        assert_eq!(edits.undo(), Some(2));
        assert_eq!(edits.undo(), Some(1));
        assert!(edits.is_deleted(1) && edits.is_deleted(3));
        edits.restore(2);
        edits.restore(2);
        edits.restore(5);
        edits.restore(7);
        assert!(edits.is_empty() && !edits.is_unsaved());
        assert_eq!(saved(&edits, &data, &index, 100), data);
        // Neighbours deleted apart come back apart.
        edits.delete(2..3);
        edits.delete(3..4);
        assert_eq!(edits.changes(), [Change::Deleted(2..4)]);
        edits.restore(3);
        assert_eq!(edits.changes(), [Change::Deleted(2..3)]);
    }

    #[test]
    fn bytes_change_with_the_record_length() {
        let data = document();
        let index = Index::build(&data);
        let mut edits = Edits::default();
        let mut record = edits.record(&data, &index, 2).unwrap();
        let last = record.bytes.len();
        // "P1" becomes "X1Y", its TRN one byte longer.
        record.set_byte(last - 2, 0xE7).unwrap();
        record.insert(last, 0xE8).unwrap();
        record.set_byte(9 + 2, 5).unwrap();
        assert_eq!(usize::from(record.record.length), last);
        assert!(edits.replace(&data, &index, 2, record.clone()));
        assert!(!edits.replace(&data, &index, 2, record.clone()), "same");
        let out = saved(&edits, &data, &index, 10);
        let copy = Index::build(&out);
        assert!(copy.anomalies.is_empty());
        let text = describe(&out, &copy.records, 2, CodePage::Cp500, 9);
        assert_eq!(text.as_deref(), Some("X1Y"));
        record.remove(last).unwrap();
        assert_eq!(usize::from(record.record.length), last - 1);

        // Computed, or needed to recognize the record.
        for at in [0, 1, 2] {
            assert_eq!(record.set_byte(at, 0), Err(EditError::Computed));
        }
        assert_eq!(record.set_byte(3, 0), Err(EditError::Unrecognizable));
        assert_eq!(record.set_byte(last, 0), Err(EditError::Computed));
        assert_eq!(record.insert(8, 0), Err(EditError::Computed));
        assert_eq!(record.remove(8), Err(EditError::Computed));
        // The type follows its bytes.
        record.set_byte(4, 0xEE).unwrap();
        record.set_byte(5, 0xEE).unwrap();
        assert_eq!(record.record.id, SfId(NOP));
    }

    #[test]
    fn lines_change_with_their_rdw() {
        let mut data = rdw(&ebcdic("LINE 1"));
        data.extend(rdw(&ebcdic("LINE 2")));
        let index = Index::build_with(&data, crate::Envelope::Rdw);
        let mut edits = Edits::default();
        let mut line = edits.record(&data, &index, 0).unwrap();
        line.insert(4, 0xC1).unwrap();
        assert_eq!(line.bytes[..5], [0, 13, 0, 0, 0xC1]);
        assert_eq!(line.set_byte(1, 9), Err(EditError::Computed));
        assert_eq!(line.set_byte(4, 0x5A), Err(EditError::Unrecognizable));
        edits.replace(&data, &index, 0, line);
        let copy = Index::build_with(&saved(&edits, &data, &index, 9), crate::Envelope::Rdw);
        assert!(copy.anomalies.is_empty());
        assert_eq!(copy.records.len(), 2);
    }

    const CP500: CodePage = CodePage::Cp500;

    /// Number of the part with this label in record `rec`.
    fn part(data: &[u8], index: &Index, rec: usize, label: &str) -> usize {
        let decoded = decode_in(data, &index.records, rec, CP500);
        let flat = decoded.flatten();
        flat.iter().position(|(_, p)| p.label == label).unwrap()
    }

    fn set_one(data: &[u8], label: &str, value: FieldValue) -> Result<Edits, EditError> {
        let index = Index::build(data);
        let mut edits = Edits::default();
        let n = part(data, &index, 0, label);
        edits.set_field(data, &index, 0, n, &value, CP500)?;
        Ok(edits)
    }

    fn text(value: &str) -> FieldValue {
        FieldValue::Text(value.to_owned())
    }

    #[test]
    fn values_fit_their_fields() {
        // IPS: a name, two signed offsets of 3 bytes.
        let mut data = ebcdic("SEG1").to_vec();
        data.extend([0, 0, 1, 0xFF, 0xFF, 0xFF]);
        let data = SfBuilder::new([0xD3, 0xAF, 0x5F]).data(&data).build();
        let index = Index::build(&data);
        let edits = set_one(&data, "YpsOset", FieldValue::Number(-300)).unwrap();
        assert_eq!(edits.edited(0).unwrap().bytes[20..], [0xFF, 0xFE, 0xD4]);
        let range = EditError::OutOfRange {
            min: -(1 << 23),
            max: (1 << 23) - 1,
        };
        let too_far = set_one(&data, "YpsOset", FieldValue::Number(1 << 23));
        assert_eq!(too_far.unwrap_err(), range);
        let edits = set_one(&data, "PsegName", text("S2")).unwrap();
        assert_eq!(edits.edited(0).unwrap().bytes[9..17], ebcdic("S2"));
        let error = set_one(&data, "PsegName", text("TOO LONG 1")).unwrap_err();
        assert_eq!(error, EditError::TextTooLong { max: 8 });
        assert_eq!(
            set_one(&data, "PsegName", text("€")).unwrap_err(),
            EditError::Unencodable('€')
        );
        // The introducer is set from the record.
        let field = Edits::default().field(&data, &index, 0, 2, CP500);
        assert_eq!(field, Err(EditError::Untyped));
    }

    #[test]
    fn lengths_follow_in_triplets_and_groups() {
        // MCF: a group of an FQN and a local ID.
        let mut triplet = vec![12, 0x02, 0x84, 0];
        triplet.extend(ebcdic("C0H200"));
        let mut group = vec![0, 2 + 12 + 4];
        group.extend(triplet);
        group.extend([4, 0x24, 5, 1]);
        let data = SfBuilder::new([0xD3, 0xAB, 0x8A]).data(&group).build();
        let edits = set_one(&data, "FQName", text("LONGERNAME")).unwrap();
        let bytes = &edits.edited(0).unwrap().bytes;
        assert_eq!(bytes[9..13], [0, 20, 14, 0x02]);
        assert_eq!(bytes.len(), data.len() + 2);
        assert_eq!(bytes[1..3], [0, (data.len() + 1) as u8]);
        let error = set_one(&data, "FQName", text(&"A".repeat(300))).unwrap_err();
        assert_eq!(error, EditError::TextTooLong { max: 250 });
        for (label, error) in [
            ("Tlength", EditError::Length),
            ("RGLength", EditError::Length),
            ("Tid", EditError::Identifier),
        ] {
            let index = Index::build(&data);
            let n = part(&data, &index, 0, label);
            let field = Edits::default().field(&data, &index, 0, n, CP500);
            assert_eq!(field, Err(error));
        }
    }

    #[test]
    fn begin_and_end_are_renamed_together() {
        let data = document();
        let index = Index::build(&data);
        let mut edits = Edits::default();
        let n = part(&data, &index, 1, "PageName");
        // From the End as well as from the Begin.
        for (rec, name) in [(1, "NEW"), (3, "NEWER")] {
            assert_eq!(
                edits.set_field(&data, &index, rec, n, &text(name), CP500),
                Ok(true)
            );
            assert_eq!(edits.name(&data, &index, 1), Some(ebcdic(name)));
            assert_eq!(edits.edited(3).unwrap().bytes[9..17], ebcdic(name));
        }
        assert_eq!(edits.len(), 2);
        edits.undo();
        assert_eq!(edits.name(&data, &index, 1), Some(ebcdic("NEW")));
        edits.undo();
        assert!(edits.is_empty());
        // An End named otherwise is left as it is.
        let mut data = SfBuilder::new(BPG).data(&ebcdic("P1")).build();
        data.extend(SfBuilder::new(EPG).data(&[0xFF; 8]).build());
        let index = Index::build(&data);
        edits
            .set_field(&data, &index, 0, n, &text("P2"), CP500)
            .unwrap();
        assert!(edits.edited(1).is_none());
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
