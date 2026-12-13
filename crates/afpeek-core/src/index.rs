//! Lightweight index: one pass recording each structured field's position, without decoding it.

use crate::introducer::{CARRIAGE_CONTROL, INTRODUCER_LEN, Introducer, SfId};

/// Index entry for one structured field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SfEntry {
    /// Offset of the `0x5A`.
    pub offset: u64,
    pub id: SfId,
    /// Length from the introducer (excluding `0x5A`).
    pub length: u16,
    pub flags: u8,
}

impl SfEntry {
    /// Bytes occupied in the file, `0x5A` included.
    pub fn span(&self) -> u64 {
        1 + u64::from(self.length)
    }
}

/// Problem found while indexing; indexing carries on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Anomaly {
    /// Expected `0x5A` missing; skipped to the next one.
    MissingCarriageControl { offset: u64, skipped: u64 },
    /// Length shorter than the introducer or past end of file.
    BadLength { offset: u64, length: u16 },
}

#[derive(Debug, Default)]
pub struct Index {
    pub entries: Vec<SfEntry>,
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
                index.anomalies.push(Anomaly::MissingCarriageControl {
                    offset: pos as u64,
                    skipped: (next - pos) as u64,
                });
                pos = next;
                continue;
            }

            let Some(sfi) = Introducer::parse(&data[pos + 1..]) else {
                index.anomalies.push(Anomaly::BadLength {
                    offset: pos as u64,
                    length: 0,
                });
                break;
            };
            let span = 1 + usize::from(sfi.length);
            if usize::from(sfi.length) < INTRODUCER_LEN || pos + span > data.len() {
                index.anomalies.push(Anomaly::BadLength {
                    offset: pos as u64,
                    length: sfi.length,
                });
                pos += 1;
                continue;
            }

            index.entries.push(SfEntry {
                offset: pos as u64,
                id: sfi.id,
                length: sfi.length,
                flags: sfi.flags,
            });
            pos += span;
        }

        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sf(id: [u8; 3], data: &[u8]) -> Vec<u8> {
        let len = (INTRODUCER_LEN + data.len()) as u16;
        let mut v = vec![CARRIAGE_CONTROL];
        v.extend_from_slice(&len.to_be_bytes());
        v.extend_from_slice(&id);
        v.extend_from_slice(&[0, 0, 0]);
        v.extend_from_slice(data);
        v
    }

    #[test]
    fn indexes_consecutive_fields() {
        let mut file = sf([0xD3, 0xA8, 0xAF], b"PAGE0001");
        file.extend(sf([0xD3, 0xA9, 0xAF], b"PAGE0001"));
        let index = Index::build(&file);
        assert_eq!(index.entries.len(), 2);
        assert_eq!(index.entries[1].offset, 17);
        assert!(index.anomalies.is_empty());
    }

    #[test]
    fn resyncs_after_garbage() {
        let mut file = vec![0x00, 0x01, 0x02];
        file.extend(sf([0xD3, 0xA8, 0xAF], b""));
        let index = Index::build(&file);
        assert_eq!(index.entries.len(), 1);
        assert_eq!(
            index.anomalies,
            vec![Anomaly::MissingCarriageControl {
                offset: 0,
                skipped: 3
            }]
        );
    }
}
