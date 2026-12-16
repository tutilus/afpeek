//! The listed rows: records and index anomalies interleaved by file offset,
//! without copying the index.

use afpeek_core::{Anomaly, Index, SfLayout};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Record(usize),
    Anomaly(usize),
}

#[derive(Debug, Default)]
pub struct Rows {
    /// Row of each index anomaly, increasing.
    anomaly_rows: Vec<usize>,
}

impl Rows {
    /// Places anomalies added to `index` since the last call. Rows already placed
    /// never move: later records always come after earlier anomalies.
    pub fn update(&mut self, index: &Index) {
        for k in self.anomaly_rows.len()..index.anomalies.len() {
            let offset = index.anomalies[k].offset;
            // An anomaly comes before a record at the same offset.
            let records_before = index.records.partition_point(|r| r.offset < offset);
            self.anomaly_rows.push(k + records_before);
        }
    }

    pub fn len(&self, index: &Index) -> usize {
        index.records.len() + self.anomaly_rows.len()
    }

    pub fn get(&self, row: usize) -> Row {
        match self.anomaly_rows.binary_search(&row) {
            Ok(k) => Row::Anomaly(k),
            Err(k) => Row::Record(row - k),
        }
    }

    pub fn row_of_record(&self, i: usize) -> usize {
        // Anomaly k sits after `anomaly_rows[k] - k` records, which never decreases.
        let (mut lo, mut hi) = (0, self.anomaly_rows.len());
        while lo < hi {
            let k = (lo + hi) / 2;
            if self.anomaly_rows[k] - k <= i {
                lo = k + 1;
            } else {
                hi = k;
            }
        }
        i + lo
    }

    pub fn row_of_anomaly(&self, k: usize) -> usize {
        self.anomaly_rows[k]
    }

    /// Last index anomaly at `row` or above it.
    pub fn anomaly_up_to(&self, row: usize) -> Option<usize> {
        self.anomaly_rows
            .partition_point(|&r| r <= row)
            .checked_sub(1)
    }

    /// Record shown at `row`, or the one following an anomaly row (if any).
    pub fn record_at(&self, row: usize) -> usize {
        match self.get(row) {
            Row::Record(i) => i,
            Row::Anomaly(k) => self.anomaly_rows[k] - k,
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
            Row::Record(i) => !layout_anomalies(data, index, i).is_empty(),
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
        rows.update(&index);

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
        rows.update(&index);
        index.records.push(rec(10, 0));
        rows.update(&index);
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
        rows.update(&index);
        for i in 0..3 {
            assert_eq!(rows.get(rows.row_of_record(i)), Row::Record(i));
        }
        assert_eq!(rows.record_at(0), 0);
        assert_eq!(rows.record_at(3), 2);
        assert_eq!(rows.record_at(5), 2);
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
        rows.update(&index);

        assert_eq!(rows.find_anomaly(&index, &data, 0, true), Some(1));
        assert_eq!(rows.find_anomaly(&index, &data, 1, true), Some(3));
        assert_eq!(rows.find_anomaly(&index, &data, 3, true), None);
        assert_eq!(rows.find_anomaly(&index, &data, 3, false), Some(1));
        assert_eq!(rows.find_anomaly(&index, &data, 1, false), None);
    }
}
