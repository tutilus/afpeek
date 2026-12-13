//! Lightweight index: one pass recording each record's position, without decoding it.

use crate::anomaly::{Anomaly, AnomalyKind};
use crate::introducer::{CARRIAGE_CONTROL, INTRODUCER_LEN, Introducer, SfId};

/// One record of the file: for now, always a structured field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    /// Offset of the `0x5A`.
    pub offset: u64,
    /// Length from the introducer (excluding `0x5A`).
    pub length: u16,
    pub id: SfId,
    pub flags: u8,
}

impl Record {
    /// Bytes occupied in the file, `0x5A` included.
    pub fn span(&self) -> u64 {
        1 + u64::from(self.length)
    }

    /// End offset (exclusive).
    pub fn end(&self) -> u64 {
        self.offset + self.span()
    }
}

#[derive(Debug, Default)]
pub struct Index {
    pub records: Vec<Record>,
    pub anomalies: Vec<Anomaly>,
}

impl Index {
    /// Indexes a file whose structured fields all start with `0x5A`.
    pub fn build(data: &[u8]) -> Self {
        let mut index = Index::default();
        let mut pos = 0usize;

        while pos < data.len() {
            if data[pos] != CARRIAGE_CONTROL {
                let next = data[pos..]
                    .iter()
                    .position(|&b| b == CARRIAGE_CONTROL)
                    .map_or(data.len(), |p| pos + p);
                index.push_anomaly(
                    pos,
                    AnomalyKind::MissingCarriageControl {
                        skipped: (next - pos) as u64,
                    },
                );
                pos = next;
                continue;
            }

            let Some(sfi) = Introducer::parse(&data[pos + 1..]) else {
                // Truncated introducer at end of file.
                index.push_anomaly(pos, AnomalyKind::BadLength { length: 0 });
                break;
            };
            let span = 1 + usize::from(sfi.length);
            if usize::from(sfi.length) < INTRODUCER_LEN || pos + span > data.len() {
                index.push_anomaly(pos, AnomalyKind::BadLength { length: sfi.length });
                pos += 1;
                continue;
            }

            index.records.push(Record {
                offset: pos as u64,
                length: sfi.length,
                id: sfi.id,
                flags: sfi.flags,
            });
            pos += span;
        }

        index
    }

    fn push_anomaly(&mut self, pos: usize, kind: AnomalyKind) {
        self.anomalies.push(Anomaly::new(pos as u64, kind));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{BPG, EPG, Padding, SfBuilder};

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
        file.extend(SfBuilder::new(BPG).build());
        let index = Index::build(&file);
        assert_eq!(index.records.len(), 1);
        assert_eq!(
            index.anomalies,
            vec![Anomaly::new(
                0,
                AnomalyKind::MissingCarriageControl { skipped: 3 }
            )]
        );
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
}
