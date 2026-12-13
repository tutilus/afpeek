//! Structured Field Introducer (SFI) and the physical layout of a structured field.

use std::{fmt, ops::Range};

use crate::anomaly::{Anomaly, AnomalyKind};
use crate::index::Record;

/// Carriage control byte preceding each structured field.
pub const CARRIAGE_CONTROL: u8 = 0x5A;
/// Introducer length, excluding `0x5A` and any extension.
pub const INTRODUCER_LEN: usize = 8;

/// 3-byte structured field identifier (`D3 tt cc`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SfId(pub [u8; 3]);

impl SfId {
    /// Placeholder ID for line data records (not a structured field).
    pub const LINE_DATA: SfId = SfId([0, 0, 0]);

    /// Class code (byte 1): `D3` for MO:DCA.
    pub fn class_code(self) -> u8 {
        self.0[0]
    }

    /// Type code (byte 2): Begin, End, Descriptor, Data…
    pub fn type_code(self) -> u8 {
        self.0[1]
    }

    /// Category code (byte 3): the component built (page, document…).
    pub fn category_code(self) -> u8 {
        self.0[2]
    }
}

impl fmt::Debug for SfId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SfId({self})")
    }
}

impl fmt::Display for SfId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a:02X}{b:02X}{c:02X}")
    }
}

/// Decoded introducer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Introducer {
    /// Introducer + extension + data + padding, excluding `0x5A`.
    pub length: u16,
    pub id: SfId,
    pub flags: u8,
    pub reserved: u16,
}

impl Introducer {
    /// Bit 0 (MSB): an extension follows the introducer.
    pub const FLAG_EXTENSION: u8 = 0x80;
    /// Bit 2: the data is segmented.
    pub const FLAG_SEGMENTED: u8 = 0x20;
    /// Bit 4: the data ends with padding.
    pub const FLAG_PADDING: u8 = 0x08;

    /// Parses the 8 introducer bytes (without `0x5A`).
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let b: &[u8; INTRODUCER_LEN] = bytes.get(..INTRODUCER_LEN)?.try_into().ok()?;
        Some(Self {
            length: u16::from_be_bytes([b[0], b[1]]),
            id: SfId([b[2], b[3], b[4]]),
            flags: b[5],
            reserved: u16::from_be_bytes([b[6], b[7]]),
        })
    }

    pub fn has_extension(&self) -> bool {
        self.flags & Self::FLAG_EXTENSION != 0
    }

    pub fn is_segmented(&self) -> bool {
        self.flags & Self::FLAG_SEGMENTED != 0
    }

    pub fn has_padding(&self) -> bool {
        self.flags & Self::FLAG_PADDING != 0
    }
}

/// Physical parts of a structured field, as absolute file ranges (MO:DCA ch. 3, p. 24).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SfLayout {
    /// The `0x5A`, plus the RDW if any.
    pub prefix: Range<u64>,
    pub introducer: Range<u64>,
    /// Starts with its own length byte.
    pub extension: Option<Range<u64>>,
    pub data: Range<u64>,
    pub padding: Option<Range<u64>>,
}

impl SfLayout {
    /// Splits `rec` within `file`. Inconsistent lengths are reported and clamped,
    /// so every range stays inside the file.
    pub fn compute(file: &[u8], rec: &Record) -> (Self, Vec<Anomaly>) {
        let mut anomalies = Vec::new();
        let file_len = file.len() as u64;
        let byte = |pos: u64| file[pos as usize];

        let start = rec.offset.min(file_len);
        let prefix = start..(start + u64::from(rec.prefix)).min(file_len);
        let mut end = rec.end();
        if usize::from(rec.length) < INTRODUCER_LEN || end > file_len {
            anomalies.push(Anomaly::new(
                start,
                AnomalyKind::BadLength { length: rec.length },
            ));
            end = end.max(prefix.end + INTRODUCER_LEN as u64).min(file_len);
        }
        let introducer = prefix.end..(prefix.end + INTRODUCER_LEN as u64).min(end);
        let mut data_start = introducer.end;

        let extension = (rec.flags & Introducer::FLAG_EXTENSION != 0).then(|| {
            let len = if data_start < end {
                byte(data_start)
            } else {
                0
            };
            let ext_end = data_start + u64::from(len);
            if len == 0 || ext_end > end {
                anomalies.push(Anomaly::new(
                    start,
                    AnomalyKind::BadExtension { length: len },
                ));
            }
            // A zero length still covers its own length byte.
            let range = data_start..ext_end.max(data_start + 1).min(end);
            data_start = range.end;
            range
        });

        let padding = (rec.flags & Introducer::FLAG_PADDING != 0)
            .then(|| {
                let avail = end - data_start;
                let len = match avail {
                    0 => 0,
                    _ if byte(end - 1) != 0 => u16::from(byte(end - 1)),
                    // Long form: 2-byte length before a final X'00', at least 3 bytes.
                    1 | 2 => 0,
                    _ => match u16::from_be_bytes([byte(end - 3), byte(end - 2)]) {
                        n if n < 3 => 0,
                        n => n,
                    },
                };
                if len == 0 || u64::from(len) > avail {
                    anomalies.push(Anomaly::new(start, AnomalyKind::BadPadding { length: len }));
                    return None;
                }
                Some(end - u64::from(len)..end)
            })
            .flatten();

        let data = data_start..padding.as_ref().map_or(end, |p| p.start);
        let layout = Self {
            prefix,
            introducer,
            extension,
            data,
            padding,
        };
        (layout, anomalies)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bpg() {
        // BPG (Begin Page), length 16, no flags.
        let raw = [0x00, 0x10, 0xD3, 0xA8, 0xAF, 0x00, 0x00, 0x00];
        let sfi = Introducer::parse(&raw).unwrap();
        assert_eq!(sfi.length, 16);
        assert_eq!(sfi.id.to_string(), "D3A8AF");
        assert!(!sfi.has_extension());
    }

    #[test]
    fn parse_too_short() {
        assert!(Introducer::parse(&[0x00, 0x10, 0xD3]).is_none());
    }

    use crate::index::Index;
    use crate::testutil::{BPG, EPG, Padding, SfBuilder, rdw};

    /// Layout of the last record of `file`.
    fn layout(file: &[u8]) -> (SfLayout, Vec<Anomaly>) {
        let index = Index::build(file);
        assert!(index.anomalies.is_empty(), "{:?}", index.anomalies);
        SfLayout::compute(file, index.records.last().unwrap())
    }

    fn bad(kind: AnomalyKind) -> Vec<Anomaly> {
        vec![Anomaly::new(0, kind)]
    }

    #[test]
    fn plain_field() {
        let file = SfBuilder::new(BPG).data(b"PAGE0001").build();
        let (l, anomalies) = layout(&file);
        assert_eq!(l.prefix, 0..1);
        assert_eq!(l.introducer, 1..9);
        assert_eq!(l.extension, None);
        assert_eq!(l.data, 9..17);
        assert_eq!(l.padding, None);
        assert!(anomalies.is_empty());
    }

    #[test]
    fn ranges_are_absolute() {
        let mut file = SfBuilder::new(BPG).data(b"PAGE0001").build();
        file.extend(SfBuilder::new(EPG).data(b"AB").build());
        let (l, _) = layout(&file);
        assert_eq!(l.prefix, 17..18);
        assert_eq!(l.data, 26..28);
    }

    #[test]
    fn rdw_prefix() {
        let mut file = rdw(&SfBuilder::new(BPG).data(b"AB").build());
        file.extend(rdw(&SfBuilder::new(EPG).build()));
        let index = Index::build(&file);
        let (l, anomalies) = SfLayout::compute(&file, &index.records[0]);
        assert_eq!(l.prefix, 0..5);
        assert_eq!(l.introducer, 5..13);
        assert_eq!(l.data, 13..15);
        assert!(anomalies.is_empty());
    }

    #[test]
    fn extension_precedes_data() {
        let file = SfBuilder::new(BPG).extension(b"EXT").data(b"AB").build();
        let (l, anomalies) = layout(&file);
        assert_eq!(l.extension, Some(9..13));
        assert_eq!(&file[9..13], b"\x04EXT");
        assert_eq!(l.data, 13..15);
        assert!(anomalies.is_empty());
    }

    #[test]
    fn short_padding() {
        let file = SfBuilder::new(BPG)
            .data(b"AB")
            .padding(Padding::Short(3))
            .build();
        let (l, anomalies) = layout(&file);
        assert_eq!(l.data, 9..11);
        assert_eq!(l.padding, Some(11..14));
        assert!(anomalies.is_empty());
    }

    #[test]
    fn long_padding() {
        let file = SfBuilder::new(BPG)
            .data(b"AB")
            .padding(Padding::Long(300))
            .build();
        let (l, anomalies) = layout(&file);
        assert_eq!(l.data, 9..11);
        assert_eq!(l.padding, Some(11..311));
        assert!(anomalies.is_empty());
    }

    #[test]
    fn extension_data_and_padding_together() {
        let file = SfBuilder::new(BPG)
            .extension(b"X")
            .data(b"AB")
            .padding(Padding::Short(1))
            .build();
        let (l, anomalies) = layout(&file);
        assert_eq!(l.extension, Some(9..11));
        assert_eq!(l.data, 11..13);
        assert_eq!(l.padding, Some(13..14));
        assert!(anomalies.is_empty());
    }

    #[test]
    fn zero_extension_length_covers_its_byte() {
        let file = SfBuilder::new(BPG)
            .flags(Introducer::FLAG_EXTENSION)
            .data(b"\x00AB")
            .build();
        let (l, anomalies) = layout(&file);
        assert_eq!(l.extension, Some(9..10));
        assert_eq!(l.data, 10..12);
        assert_eq!(anomalies, bad(AnomalyKind::BadExtension { length: 0 }));
    }

    #[test]
    fn extension_past_end_is_clamped() {
        let file = SfBuilder::new(BPG)
            .flags(Introducer::FLAG_EXTENSION)
            .data(b"\xFFAB")
            .build();
        let (l, anomalies) = layout(&file);
        assert_eq!(l.extension, Some(9..12));
        assert_eq!(l.data, 12..12);
        assert_eq!(anomalies, bad(AnomalyKind::BadExtension { length: 0xFF }));
    }

    #[test]
    fn padding_larger_than_data_is_ignored() {
        let file = SfBuilder::new(BPG)
            .flags(Introducer::FLAG_PADDING)
            .data(b"AB\x10")
            .build();
        let (l, anomalies) = layout(&file);
        assert_eq!(l.padding, None);
        assert_eq!(l.data, 9..12);
        assert_eq!(anomalies, bad(AnomalyKind::BadPadding { length: 0x10 }));
    }

    #[test]
    fn long_padding_below_three_is_invalid() {
        let file = SfBuilder::new(BPG)
            .flags(Introducer::FLAG_PADDING)
            .data(b"AB\x00\x02\x00")
            .build();
        let (l, anomalies) = layout(&file);
        assert_eq!(l.padding, None);
        assert_eq!(anomalies, bad(AnomalyKind::BadPadding { length: 0 }));
    }

    #[test]
    fn padding_flag_without_data() {
        let file = SfBuilder::new(BPG).flags(Introducer::FLAG_PADDING).build();
        let (l, anomalies) = layout(&file);
        assert_eq!(l.padding, None);
        assert_eq!(l.data, 9..9);
        assert_eq!(anomalies, bad(AnomalyKind::BadPadding { length: 0 }));
    }

    #[test]
    fn record_past_end_of_file_is_clamped() {
        let file = SfBuilder::new(BPG).data(b"AB").build();
        let rec = Record {
            offset: 0,
            length: 100,
            id: SfId(BPG),
            flags: 0,
            prefix: 1,
        };
        let (l, anomalies) = SfLayout::compute(&file, &rec);
        assert_eq!(l.data, 9..11);
        assert_eq!(anomalies, bad(AnomalyKind::BadLength { length: 100 }));
    }
}
