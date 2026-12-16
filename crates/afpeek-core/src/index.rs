//! Lightweight index: one pass recording each record's position, without decoding it.

use crate::anomaly::{Anomaly, AnomalyKind};
use crate::envelope::{self, Envelope, RDW_LEN, rdw_span};
use crate::introducer::{CARRIAGE_CONTROL, INTRODUCER_LEN, Introducer, SfId};
use crate::summary::{RecordCounts, Summary};
use crate::tree::{RecIdx, Tree, TreeBuilder};

/// One record of the file: a structured field, or a line of data (RDW envelope).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    /// Record start, prefix included.
    pub offset: u64,
    /// Structured field: length from the introducer. Line data: data length.
    pub length: u16,
    pub id: SfId,
    pub flags: u8,
    /// Bytes before the introducer (or line data): 1 for `0x5A`, 5 for RDW + `0x5A`, 4 for RDW.
    pub prefix: u8,
}

impl Record {
    pub fn span(&self) -> u64 {
        u64::from(self.prefix) + u64::from(self.length)
    }

    /// End offset (exclusive).
    pub fn end(&self) -> u64 {
        self.offset + self.span()
    }

    pub fn is_line_data(&self) -> bool {
        self.id == SfId::LINE_DATA
    }

    /// Whether [`SfLayout::compute`](crate::SfLayout::compute) may report anomalies:
    /// indexed lengths are valid, so only an extension or padding can be wrong.
    pub fn has_optional_parts(&self) -> bool {
        !self.is_line_data()
            && self.flags & (Introducer::FLAG_EXTENSION | Introducer::FLAG_PADDING) != 0
    }
}

#[derive(Debug, Default)]
pub struct Index {
    pub records: Vec<Record>,
    /// Sorted by offset.
    pub anomalies: Vec<Anomaly>,
    pub tree: Tree,
    pub summary: Summary,
}

impl Index {
    /// Indexes the whole file in one go, detecting its envelope.
    pub fn build(data: &[u8]) -> Self {
        Self::build_with(data, envelope::detect(data))
    }

    pub fn build_with(data: &[u8], envelope: Envelope) -> Self {
        let mut index = Index::default();
        IndexBuilder::new(data, envelope).advance(usize::MAX, &mut index);
        index
    }

    /// Record holding the byte at `offset`, prefix included; `None` between records.
    pub fn at_offset(&self, offset: u64) -> Option<RecIdx> {
        let i = self
            .records
            .partition_point(|r| r.offset <= offset)
            .checked_sub(1)?;
        (offset < self.records[i].end()).then_some(i as RecIdx)
    }

    /// Appends a chunk produced by [`IndexBuilder::advance`].
    pub fn append(&mut self, chunk: Index) {
        self.records.extend(chunk.records);
        self.anomalies.extend(chunk.anomalies);
        self.tree.append(chunk.tree);
        self.summary.merge(&chunk.summary);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Bytes processed.
    pub done: u64,
    pub total: u64,
}

impl Progress {
    pub fn is_complete(&self) -> bool {
        self.done >= self.total
    }

    pub fn ratio(&self) -> f64 {
        if self.total == 0 {
            1.0
        } else {
            self.done as f64 / self.total as f64
        }
    }
}

/// Resumable indexing pass. Each [`advance`](Self::advance) call appends to a
/// caller-provided `Index`, so a background thread can ship chunks without copies.
pub struct IndexBuilder<'a> {
    data: &'a [u8],
    envelope: Envelope,
    pos: usize,
    /// Records indexed so far.
    records: RecIdx,
    tree: TreeBuilder,
    counts: RecordCounts,
}

impl<'a> IndexBuilder<'a> {
    pub fn new(data: &'a [u8], envelope: Envelope) -> Self {
        Self {
            data,
            envelope,
            pos: 0,
            records: 0,
            tree: TreeBuilder::default(),
            counts: RecordCounts::default(),
        }
    }

    pub fn envelope(&self) -> Envelope {
        self.envelope
    }

    pub fn progress(&self) -> Progress {
        Progress {
            done: self.pos as u64,
            total: self.data.len() as u64,
        }
    }

    /// Indexes at least `budget_bytes` (or up to the end), appending to `out`:
    /// a fresh chunk, or the index built so far by this builder.
    pub fn advance(&mut self, budget_bytes: usize, out: &mut Index) -> Progress {
        let base = self.tree.base(out);
        let stop = self.pos.saturating_add(budget_bytes).min(self.data.len());
        let was_complete = self.progress().is_complete();
        let anomalies = out.anomalies.len();
        while self.pos < stop {
            let before = out.records.len();
            match self.envelope {
                Envelope::Sf => self.next_sf(out),
                Envelope::Rdw => self.next_rdw(out),
            }
            if let Some(&rec) = out.records.get(before) {
                self.counts.add(rec.id);
                self.tree.record(self.data, &rec, self.records, out, base);
                self.records += 1;
            }
        }
        if !was_complete && self.progress().is_complete() && self.records > 0 {
            let end = self.data.len() as u64;
            self.tree.finish(end, self.records - 1, out, base);
        }
        let Index {
            anomalies: all,
            summary,
            ..
        } = out;
        summary.anomalies(&all[anomalies..]);
        self.counts.flush(summary);
        self.progress()
    }

    fn next_sf(&mut self, out: &mut Index) {
        let (data, pos) = (self.data, self.pos);
        if data[pos] != CARRIAGE_CONTROL {
            let next =
                memchr::memchr(CARRIAGE_CONTROL, &data[pos..]).map_or(data.len(), |p| pos + p);
            self.skip_to(next, out);
            return;
        }
        let Some(sfi) = Introducer::parse(&data[pos + 1..]) else {
            // Truncated introducer at end of file.
            push(out, pos, AnomalyKind::BadLength { length: 0 });
            self.pos = data.len();
            return;
        };
        let span = 1 + usize::from(sfi.length);
        if usize::from(sfi.length) < INTRODUCER_LEN || pos + span > data.len() {
            push(out, pos, AnomalyKind::BadLength { length: sfi.length });
            self.pos += 1;
            return;
        }
        out.records.push(Record {
            offset: pos as u64,
            length: sfi.length,
            id: sfi.id,
            flags: sfi.flags,
            prefix: 1,
        });
        self.pos += span;
    }

    fn next_rdw(&mut self, out: &mut Index) {
        let (data, pos) = (self.data, self.pos);
        let len = data
            .get(pos..pos + 2)
            .map_or(0, |b| usize::from(u16::from_be_bytes([b[0], b[1]])));
        if len < RDW_LEN || pos + len > data.len() {
            let next = self.find_rdw(pos + 1);
            self.skip_to(next, out);
            return;
        }
        let body = &data[pos + RDW_LEN..pos + len];
        let record = if body.first() == Some(&CARRIAGE_CONTROL) {
            // The RDW frames the record; the introducer must agree with it.
            match Introducer::parse(&body[1..]) {
                Some(sfi) => {
                    if usize::from(sfi.length) != body.len() - 1 {
                        push(out, pos, AnomalyKind::BadLength { length: sfi.length });
                    }
                    Record {
                        offset: pos as u64,
                        length: (body.len() - 1) as u16,
                        id: sfi.id,
                        flags: sfi.flags,
                        prefix: (RDW_LEN + 1) as u8,
                    }
                }
                None => {
                    push(out, pos, AnomalyKind::BadLength { length: 0 });
                    self.pos += len;
                    return;
                }
            }
        } else {
            Record {
                offset: pos as u64,
                length: body.len() as u16,
                id: SfId::LINE_DATA,
                flags: 0,
                prefix: RDW_LEN as u8,
            }
        };
        out.records.push(record);
        self.pos += len;
    }

    /// Next position from `from` holding a valid RDW structured field followed by
    /// another valid record (or the end of file), to avoid false positives.
    fn find_rdw(&self, from: usize) -> usize {
        let data = self.data;
        let mut search = from + RDW_LEN;
        while let Some(p) = data
            .get(search..)
            .and_then(|d| memchr::memchr(CARRIAGE_CONTROL, d))
        {
            let start = search + p - RDW_LEN;
            if let Some(span) = rdw_span(&data[start..]) {
                let next = start + span;
                if next == data.len() || rdw_span(&data[next..]).is_some() {
                    return start;
                }
            }
            search += p + 1;
        }
        data.len()
    }

    fn skip_to(&mut self, next: usize, out: &mut Index) {
        let skipped = (next - self.pos) as u64;
        push(out, self.pos, AnomalyKind::Unrecognized { skipped });
        self.pos = next;
    }
}

fn push(out: &mut Index, pos: usize, kind: AnomalyKind) {
    out.anomalies.push(Anomaly::new(pos as u64, kind));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{BPG, EPG, NOP, Padding, SfBuilder, rdw};

    fn unrecognized(offset: u64, skipped: u64) -> Anomaly {
        Anomaly::new(offset, AnomalyKind::Unrecognized { skipped })
    }

    #[test]
    fn maps_offsets_to_records() {
        let mut file = SfBuilder::new(NOP).data(b"AB").build();
        file.extend_from_slice(b"xx");
        file.extend(SfBuilder::new(NOP).build());
        let index = Index::build(&file);
        assert_eq!(index.at_offset(0), Some(0));
        assert_eq!(index.at_offset(10), Some(0));
        assert_eq!(index.at_offset(11), None);
        assert_eq!(index.at_offset(13), Some(1));
        assert_eq!(index.at_offset(21), Some(1));
        assert_eq!(index.at_offset(22), None);
    }

    #[test]
    fn record_fits_in_16_bytes() {
        assert_eq!(size_of::<Record>(), 16);
    }

    #[test]
    fn indexes_consecutive_fields() {
        let mut file = SfBuilder::new(BPG).data(b"PAGE0001").build();
        file.extend(SfBuilder::new(EPG).data(b"PAGE0001").build());
        let index = Index::build(&file);
        assert_eq!(index.records.len(), 2);
        assert_eq!(index.records[1].offset, 17);
        assert_eq!(index.records[1].end(), 34);
        assert!(index.anomalies.is_empty());
    }

    #[test]
    fn length_covers_extension_and_padding() {
        let mut file = SfBuilder::new(BPG)
            .extension(b"EXT")
            .data(b"PAGE0001")
            .padding(Padding::Short(2))
            .build();
        file.extend(SfBuilder::new(EPG).build());
        let index = Index::build(&file);
        assert_eq!(index.records.len(), 2);
        assert_eq!(index.records[0].length, 8 + 4 + 8 + 2);
        assert!(index.anomalies.is_empty());
    }

    #[test]
    fn resyncs_after_garbage() {
        let mut file = vec![0x00, 0x01, 0x02];
        file.extend(SfBuilder::new(NOP).build());
        let index = Index::build(&file);
        assert_eq!(index.records.len(), 1);
        assert_eq!(index.anomalies, vec![unrecognized(0, 3)]);
    }

    #[test]
    fn reports_length_past_end_of_file() {
        let file = SfBuilder::new(BPG).data(b"AB").length(100).build();
        let index = Index::build(&file);
        assert!(index.records.is_empty());
        assert_eq!(
            index.anomalies[0],
            Anomaly::new(0, AnomalyKind::BadLength { length: 100 })
        );
    }

    #[test]
    fn reports_truncated_introducer() {
        let file = [CARRIAGE_CONTROL, 0x00, 0x10, 0xD3];
        let index = Index::build(&file);
        assert!(index.records.is_empty());
        assert_eq!(
            index.anomalies,
            vec![Anomaly::new(0, AnomalyKind::BadLength { length: 0 })]
        );
    }

    #[test]
    fn indexes_rdw_with_line_data() {
        let bpg = SfBuilder::new(BPG).data(b"PAGE0001").build();
        let mut file = rdw(&bpg);
        file.extend(rdw(b"HELLO"));
        file.extend(rdw(&SfBuilder::new(EPG).build()));
        let index = Index::build(&file);
        assert!(index.anomalies.is_empty(), "{:?}", index.anomalies);

        let [page, line, end] = index.records[..] else {
            panic!("{:?}", index.records)
        };
        assert_eq!((page.id, page.prefix, page.length), (SfId(BPG), 5, 16));
        assert_eq!(page.end(), 4 + bpg.len() as u64);
        assert!(line.is_line_data());
        assert_eq!((line.offset, line.prefix, line.length), (page.end(), 4, 5));
        assert_eq!(end.id, SfId(EPG));
        assert_eq!(end.end(), file.len() as u64);
    }

    #[test]
    fn rdw_trusts_framing_over_introducer() {
        let mut body = SfBuilder::new(BPG).data(b"AB").build();
        body.extend(b"XY"); // 2 bytes the introducer does not count
        let mut file = rdw(&body);
        file.extend(rdw(&SfBuilder::new(EPG).build()));
        let index = Index::build_with(&file, Envelope::Rdw);
        assert_eq!(index.records.len(), 2);
        assert_eq!(index.records[0].length, 8 + 2 + 2);
        assert_eq!(
            index.anomalies,
            vec![Anomaly::new(0, AnomalyKind::BadLength { length: 10 })]
        );
    }

    #[test]
    fn rdw_resyncs_on_next_structured_field() {
        let mut file = vec![0xFF, 0xFF, 0x00, 0x00, 0x01];
        file.extend(rdw(&SfBuilder::new(BPG).build()));
        file.extend(rdw(&SfBuilder::new(EPG).build()));
        let index = Index::build_with(&file, Envelope::Rdw);
        assert_eq!(index.records.len(), 2);
        assert_eq!(index.anomalies, vec![unrecognized(0, 5)]);
    }

    #[test]
    fn rdw_allows_empty_line() {
        let mut file = rdw(&SfBuilder::new(NOP).build());
        file.extend(rdw(b""));
        let index = Index::build_with(&file, Envelope::Rdw);
        assert!(index.anomalies.is_empty());
        assert_eq!(index.records[1].length, 0);
        assert!(index.records[1].is_line_data());
    }

    #[test]
    fn advance_respects_budget_and_resumes() {
        let mut file = Vec::new();
        for _ in 0..10 {
            file.extend(SfBuilder::new(BPG).data(b"PAGE0001").build()); // 17 bytes
        }
        let mut builder = IndexBuilder::new(&file, Envelope::Sf);
        let mut first = Index::default();
        let progress = builder.advance(40, &mut first);
        // Stops after the record crossing the budget.
        assert_eq!(first.records.len(), 3);
        assert_eq!(progress.done, 51);
        assert!(!progress.is_complete());

        let mut all = first;
        let mut rest = Index::default();
        assert!(builder.advance(usize::MAX, &mut rest).is_complete());
        all.append(rest);
        assert_eq!(all.records, Index::build(&file).records);
    }

    #[test]
    fn empty_file() {
        let index = Index::build(b"");
        assert!(index.records.is_empty() && index.anomalies.is_empty());
        let builder = IndexBuilder::new(b"", Envelope::Sf);
        assert_eq!(builder.progress().ratio(), 1.0);
        assert!(builder.progress().is_complete());
    }
}
