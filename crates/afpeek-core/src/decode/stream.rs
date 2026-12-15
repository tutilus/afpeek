//! Object data spread over consecutive records, and the units it is made of
//! (self-defining fields, drawing orders), each possibly cut by a record's bounds.

use std::ops::Range;

use super::{Decoder, Part, PartDef, Role, Value};
use crate::introducer::{SfId, SfLayout};
use crate::registry::syntax::{FieldDef, FieldType, Repeat, SequenceDef};

/// Ranges of some underlying coordinates (file or another stream), read as one.
pub(super) struct Stream {
    /// Underlying ranges, in stream order.
    pub pieces: Vec<Range<u64>>,
    /// Stream offset of each piece.
    pub starts: Vec<u64>,
}

impl Stream {
    pub fn new(pieces: Vec<Range<u64>>) -> Self {
        let mut starts = Vec::with_capacity(pieces.len());
        let mut total = 0;
        for p in &pieces {
            starts.push(total);
            total += p.end - p.start;
        }
        Self { pieces, starts }
    }

    pub fn len(&self) -> u64 {
        self.starts
            .last()
            .zip(self.pieces.last())
            .map_or(0, |(s, p)| s + p.end - p.start)
    }

    /// Underlying offset of stream offset `at`.
    pub fn map(&self, at: u64) -> Option<u64> {
        let i = self.starts.partition_point(|&s| s <= at).checked_sub(1)?;
        let pos = self.pieces[i].start + (at - self.starts[i]);
        (pos < self.pieces[i].end).then_some(pos)
    }

    /// Stream range of piece `i`.
    pub fn span(&self, i: usize) -> Range<u64> {
        let p = &self.pieces[i];
        self.starts[i]..self.starts[i] + (p.end - p.start)
    }

    /// Big-endian unsigned value of `len` bytes at `at`, if they are all there.
    /// `byte` reads an underlying offset.
    pub fn uint(&self, at: u64, len: u64, byte: impl Fn(u64) -> u8) -> Option<u64> {
        (at..at + len).try_fold(0, |n, i| Some(n << 8 | u64::from(byte(self.map(i)?))))
    }
}

/// The data of a run of records with the same ID, read as one stream.
pub(super) struct ObjectData {
    /// File ranges of the records' data.
    pub stream: Stream,
    /// The piece of the record decoded.
    pub index: usize,
    /// No data follows the stream: no record of the run comes next.
    pub last: bool,
}

impl ObjectData {
    /// Stream range of the record decoded.
    pub fn here(&self) -> Range<u64> {
        self.stream.span(self.index)
    }

    /// File offset of the record decoded's data.
    pub fn file_start(&self) -> u64 {
        self.stream.pieces[self.index].start
    }
}

/// A unit of object data at `range`, in coordinates where the window it is shown
/// in is contiguous in the file.
pub(super) struct Unit {
    pub def: Option<&'static SequenceDef>,
    pub label: String,
    /// Its header fields; the last CODE one is given the unit's name.
    pub header: &'static [FieldDef],
    pub range: Range<u64>,
}

impl Decoder<'_> {
    /// The records with `id` from the first of the run to the current one, whose
    /// data is `range`, then `ahead` bytes or more of the next ones.
    pub(super) fn object_data(&self, id: SfId, range: Range<u64>, ahead: u64) -> ObjectData {
        let records = self.records;
        let is_run = |i: usize| records.get(i).is_some_and(|r| r.id == id);
        let data = |i: usize| SfLayout::compute(self.file, &records[i]).0.data;
        let mut first = self.current;
        while first > 0 && is_run(first - 1) {
            first -= 1;
        }
        let mut pieces: Vec<_> = (first..self.current).map(data).collect();
        pieces.push(range);
        let mut next = self.current + 1;
        let mut read = 0;
        while read < ahead && is_run(next) {
            let piece = data(next);
            read += piece.end - piece.start;
            pieces.push(piece);
            next += 1;
        }
        ObjectData {
            stream: Stream::new(pieces),
            index: self.current - first,
            // Unless the index stops here, more data may come.
            last: !is_run(self.current + 1) && self.current + 1 < records.len(),
        }
    }

    /// The part of `unit` that lies in `window`, which starts at file offset
    /// `file_start`. A unit cut by the window is labeled "(continued)" or
    /// "(continues)", and so are its fields cut.
    pub(super) fn unit(&mut self, unit: &Unit, window: &Range<u64>, file_start: u64) -> Part {
        // Never below zero: stream offsets never exceed the file offsets they map to.
        let to_file = |at: u64| file_start + at - window.start;
        let starts_here = unit.range.start >= window.start;
        let ends_here = unit.range.end <= window.end;
        let mut label = unit.label.clone();
        match (starts_here, ends_here) {
            (false, false) => label.push_str(" (continued, continues)"),
            (false, true) => label.push_str(" (continued)"),
            (true, false) => label.push_str(" (continues)"),
            (true, true) => {}
        }
        let range =
            to_file(unit.range.start.max(window.start))..to_file(unit.range.end.min(window.end));
        let mut part = Part::new(range.clone(), Role::Sequence, label);
        if let Some(d) = unit.def {
            part.def = PartDef::Sequence(d);
        }
        let base = to_file(unit.range.start);
        self.clip = !(starts_here && ends_here);
        self.clip_after = !ends_here;
        let children = &mut part.children;
        let mut pos = self.fields(unit.header, base, range.start, range.end, children);
        let name_field = unit
            .header
            .iter()
            .rfind(|f| matches!(f.ty, FieldType::Code(_)));
        if let Some(Part {
            value: Value::Code { meaning, .. },
            ..
        }) = children.iter_mut().find(
            |p| matches!((p.def, name_field), (PartDef::Field(f), Some(n)) if std::ptr::eq(f, n)),
        ) {
            *meaning = unit.def.map(|d| d.name);
        }
        if let Some(d) = unit.def {
            pos = self.fields(d.fields, base, pos, range.end, children);
            if let Some(r) = d.repeat {
                pos = self.repeat(r, base, pos, range.end, children);
            }
        }
        self.clip = false;
        self.clip_after = false;
        if pos < range.end {
            children.push(Part::unparsed(pos..range.end));
        }
        part
    }

    /// Repetitions of `r` in a unit at `base`, from `from` to `end`; those that
    /// begin before `from` are in a previous record.
    pub(super) fn repeat(
        &mut self,
        r: &'static Repeat,
        base: u64,
        from: u64,
        end: u64,
        out: &mut Vec<Part>,
    ) -> u64 {
        let first = base + u64::from(r.offset);
        let size = u64::from(r.size).max(1);
        let mut pos = from;
        if first > pos {
            if first >= end {
                return pos;
            }
            out.push(Part::unparsed(pos..first));
            pos = first;
        }
        while pos < end {
            let k = (pos - first) / size;
            let start = first + k * size;
            let stop = start + size;
            let shown = pos..stop.min(end);
            let mut label = format!("{} {}", r.label, u64::from(r.first) + k);
            match (start < pos, stop > end && self.clip_after) {
                (true, true) => label.push_str(" (continued, continues)"),
                (true, false) => label.push_str(" (continued)"),
                (false, true) => label.push_str(" (continues)"),
                (false, false) => {}
            }
            let mut part = Part::new(shown.clone(), Role::Group, label);
            let after = self.fields(r.fields, start, shown.start, shown.end, &mut part.children);
            if after < shown.end {
                part.children.push(Part::unparsed(after..shown.end));
            }
            out.push(part);
            pos = shown.end;
        }
        pos
    }
}
