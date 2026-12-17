//! The listed rows: records of the file, records added and index anomalies in their
//! order, without copying the index.

use afpeek_core::{Anomaly, Edits, Index, SfLayout};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// Of the file, or added: see [`Edits::is_added`].
    Record(usize),
    Anomaly(usize),
}

/// A row that is not a record of the file.
#[derive(Debug, Clone, Copy)]
struct Extra {
    row: usize,
    /// Records of the file before it.
    before: usize,
    what: Row,
}

#[derive(Debug, Default)]
pub struct Rows {
    /// In row order.
    extras: Vec<Extra>,
    /// Position in `extras` of each index anomaly, increasing.
    anomalies: Vec<usize>,
    /// Changes `extras` was made with.
    revision: u64,
}

impl Rows {
    /// Places anomalies added to `index` since the last call, and records added by
    /// `edits`. Without the latter, rows already placed never move: later records
    /// always come after earlier anomalies.
    pub fn update(&mut self, index: &Index, edits: &Edits) {
        let mut added: Vec<(usize, usize)> = edits
            .additions_by_place()
            .map(|(before, rec)| (before as usize, rec as usize))
            .collect();
        if self.revision != edits.revision() || !added.is_empty() {
            self.revision = edits.revision();
            self.extras.clear();
            self.anomalies.clear();
        }
        added.reverse();
        for k in self.anomalies.len()..index.anomalies.len() {
            let offset = index.anomalies[k].offset;
            // An anomaly comes before a record at the same offset.
            let before = index.records.partition_point(|r| r.offset < offset);
            // Records added follow the one before them: ahead of stray bytes.
            while let Some((b, rec)) = added.pop_if(|a| a.0 <= before) {
                self.push(b, Row::Record(rec));
            }
            self.anomalies.push(self.extras.len());
            self.push(before, Row::Anomaly(k));
        }
        while let Some((before, rec)) = added.pop() {
            self.push(before, Row::Record(rec));
        }
    }

    fn push(&mut self, before: usize, what: Row) {
        let row = self.extras.len() + before;
        self.extras.push(Extra { row, before, what });
    }

    pub fn len(&self, index: &Index) -> usize {
        index.records.len() + self.extras.len()
    }

    pub fn get(&self, row: usize) -> Row {
        match self.extras.binary_search_by_key(&row, |e| e.row) {
            Ok(k) => self.extras[k].what,
            Err(k) => Row::Record(row - k),
        }
    }

    pub fn row_of_record(&self, i: usize) -> usize {
        let added = self.extras.iter().find(|e| e.what == Row::Record(i));
        match added {
            Some(extra) => extra.row,
            None => i + self.extras.partition_point(|e| e.before <= i),
        }
    }

    pub fn row_of_anomaly(&self, k: usize) -> usize {
        self.extras[self.anomalies[k]].row
    }

    /// Last index anomaly at `row` or above it.
    pub fn anomaly_up_to(&self, row: usize) -> Option<usize> {
        self.anomalies
            .partition_point(|&e| self.extras[e].row <= row)
            .checked_sub(1)
    }

    /// Record shown at `row`, or the one following an anomaly row (if any).
    pub fn record_at(&self, row: usize) -> usize {
        match self.get(row) {
            Row::Record(i) => i,
            Row::Anomaly(k) => self.extras[self.anomalies[k]].before,
        }
    }

    /// Next (or previous) row holding an anomaly, strictly after (before) `from`.
    pub fn find_anomaly(
        &self,
        index: &Index,
        data: &[u8],
        from: usize,
        forward: bool,
    ) -> Option<usize> {
        let has_anomaly = |row: usize| match self.get(row) {
            Row::Anomaly(_) => true,
            Row::Record(i) => {
                i < index.records.len() && !layout_anomalies(data, index, i).is_empty()
            }
        };
        if forward {
            (from + 1..self.len(index)).find(|&r| has_anomaly(r))
        } else {
            (0..from).rev().find(|&r| has_anomaly(r))
        }
    }
}

/// Layout anomalies of record `i`, computed only when it has optional parts.
pub fn layout_anomalies(data: &[u8], index: &Index, i: usize) -> Vec<Anomaly> {
    let rec = &index.records[i];
    if rec.has_optional_parts() {
        SfLayout::compute(data, rec).1
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use afpeek_core::{AnomalyKind, Introducer, Record, SfId};

    fn rec(offset: u64, flags: u8) -> Record {
        Record {
            offset,
            length: 8,
            id: SfId([0xD3, 0xEE, 0xEE]),
            flags,
            prefix: 1,
        }
    }

    fn anomaly(offset: u64) -> Anomaly {
        Anomaly::new(offset, AnomalyKind::Unrecognized { skipped: 1 })
    }

    #[test]
    fn interleaves_by_offset() {
        let index = Index {
            records: vec![rec(0, 0), rec(9, 0), rec(30, 0)],
            anomalies: vec![anomaly(18), anomaly(30)],
            ..Default::default()
        };
        let mut rows = Rows::default();
        rows.update(&index, &Edits::default());

        assert_eq!(rows.len(&index), 5);
        let all: Vec<_> = (0..5).map(|r| rows.get(r)).collect();
        assert_eq!(
            all,
            [
                Row::Record(0),
                Row::Record(1),
                Row::Anomaly(0),
                Row::Anomaly(1),
                Row::Record(2)
            ]
        );
        assert_eq!(rows.row_of_anomaly(1), 3);
        assert_eq!(rows.anomaly_up_to(1), None);
        assert_eq!(rows.anomaly_up_to(2), Some(0));
        assert_eq!(rows.anomaly_up_to(4), Some(1));
    }

    #[test]
    fn rows_stay_stable_across_chunks() {
        let mut index = Index {
            records: vec![rec(0, 0)],
            anomalies: vec![anomaly(9)],
            ..Default::default()
        };
        let mut rows = Rows::default();
        rows.update(&index, &Edits::default());
        index.records.push(rec(10, 0));
        rows.update(&index, &Edits::default());
        assert_eq!(rows.get(1), Row::Anomaly(0));
        assert_eq!(rows.get(2), Row::Record(1));
    }

    #[test]
    fn maps_records_to_rows() {
        let index = Index {
            records: vec![rec(0, 0), rec(9, 0), rec(30, 0)],
            anomalies: vec![anomaly(0), anomaly(18), anomaly(30)],
            ..Default::default()
        };
        let mut rows = Rows::default();
        rows.update(&index, &Edits::default());
        for i in 0..3 {
            assert_eq!(rows.get(rows.row_of_record(i)), Row::Record(i));
        }
        assert_eq!(rows.record_at(0), 0);
        assert_eq!(rows.record_at(3), 2);
        assert_eq!(rows.record_at(5), 2);
    }

    #[test]
    fn added_records_take_rows() {
        // Three records of 9 bytes, stray bytes before the last one.
        let data = [
            [0x5A, 0, 8, 0xD3, 0xEE, 0xEE, 0, 0, 0].as_slice(),
            &[0x5A, 0, 8, 0xD3, 0xEE, 0xEE, 0, 0, 0],
            &[1, 2],
            &[0x5A, 0, 8, 0xD3, 0xEE, 0xEE, 0, 0, 0],
        ]
        .concat();
        let index = Index::build(&data);
        let mut edits = Edits::default();
        let mut rows = Rows::default();
        rows.update(&index, &edits);
        assert_eq!(rows.len(&index), 4);
        let nop = SfId([0xD3, 0xEE, 0xEE]);
        let a = edits.add_record(&data, &index, 1, nop).unwrap() as usize;
        let b = edits.add_record(&data, &index, 2, nop).unwrap() as usize;
        let c = edits.add_record(&data, &index, 0, nop).unwrap() as usize;
        rows.update(&index, &edits);
        let all: Vec<_> = (0..rows.len(&index)).map(|r| rows.get(r)).collect();
        use Row::{Anomaly, Record};
        // Those added after a record come before stray bytes.
        let expected = [
            Record(0),
            Record(c),
            Record(1),
            Record(a),
            Anomaly(0),
            Record(2),
            Record(b),
        ];
        assert_eq!(all, expected);
        for (row, what) in expected.iter().enumerate() {
            match *what {
                Record(i) => assert_eq!((rows.row_of_record(i), rows.record_at(row)), (row, i)),
                Anomaly(k) => assert_eq!(rows.row_of_anomaly(k), row),
            }
        }
        while edits.undo().is_some() {}
        rows.update(&index, &edits);
        assert_eq!(rows.len(&index), 4);
    }

    #[test]
    fn finds_index_and_layout_anomalies() {
        // Record 1 (9..19) claims padding, but its only data byte, 0x40, exceeds it.
        let mut data = vec![0u8; 28];
        data[18] = 0x40;
        let mut index = Index {
            records: vec![rec(0, 0), rec(9, Introducer::FLAG_PADDING), rec(19, 0)],
            anomalies: vec![anomaly(28)],
            ..Default::default()
        };
        index.records[1].length = 9;
        let mut rows = Rows::default();
        rows.update(&index, &Edits::default());

        assert_eq!(rows.find_anomaly(&index, &data, 0, true), Some(1));
        assert_eq!(rows.find_anomaly(&index, &data, 1, true), Some(3));
        assert_eq!(rows.find_anomaly(&index, &data, 3, true), None);
        assert_eq!(rows.find_anomaly(&index, &data, 3, false), Some(1));
        assert_eq!(rows.find_anomaly(&index, &data, 1, false), None);
    }
}
