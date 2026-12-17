//! PTOCA presentation text data: control sequences and code points (PTOCA ch. 4).

use std::ops::Range;

use memchr::memmem;

use super::{Decoder, Part, PartDef, Role, Value};
use crate::anomaly::{Anomaly, AnomalyKind};
use crate::registry::ptoca::{INTRODUCER, TEXT, sequence};
use crate::text::{self, ESCAPE};

impl Decoder<'_> {
    /// Splits PTX data into control sequences and runs of code points.
    pub(super) fn ptoca(&mut self, range: Range<u64>) -> Vec<Part> {
        let mut out = Vec::new();
        let mut pos = range.start;
        // A sequence with an odd function type is followed by a chained one (p. 36).
        let mut chained = false;
        // Whether the last characters read were UTF-16BE.
        let mut wide = false;
        while pos < range.end {
            let rest = self.bytes(&(pos..range.end));
            if chained || rest.starts_with(&ESCAPE) {
                match self.control_sequence(pos, range.end, chained) {
                    Some((mut part, next_chained)) => {
                        let data = part.children.last_mut();
                        if let Some(data) = data.filter(|p| p.label == "TRNDATA") {
                            let bytes = self.bytes(&data.range);
                            data.value =
                                Value::Text(text::decode_printable(bytes, self.cp, &mut wide));
                        }
                        pos = part.range.end;
                        chained = next_chained;
                        out.push(part);
                    }
                    None => {
                        out.push(Part::unparsed(pos..range.end));
                        break;
                    }
                }
            } else {
                // Code points up to the next prefix: their encoding is the active
                // coded font's (p. 40), read here as UTF-16BE if they look so,
                // else with the default code page.
                let len = memmem::find(rest, &ESCAPE).unwrap_or(rest.len());
                let range = pos..pos + len as u64;
                let mut part = Part::new(range.clone(), Role::Text, "Text");
                let bytes = self.bytes(&range);
                part.value = Value::Text(text::decode_printable(bytes, self.cp, &mut wide));
                part.def = PartDef::Field(&TEXT);
                out.push(part);
                pos = range.end;
            }
        }
        out
    }

    /// The control sequence at `start`, and whether it chains the next one.
    /// `None` if its length is invalid: the rest of the data cannot be split.
    fn control_sequence(&mut self, start: u64, end: u64, chained: bool) -> Option<(Part, bool)> {
        let length_at = if chained { start } else { start + 2 };
        if length_at + 2 > end {
            let length = if length_at < end {
                self.file[length_at as usize]
            } else {
                0
            };
            self.anomalies.push(Anomaly::new(
                start,
                AnomalyKind::BadSequence {
                    length: u16::from(length),
                },
            ));
            return None;
        }
        let length = self.file[length_at as usize];
        let function = self.file[length_at as usize + 1];
        let stop = length_at + u64::from(length);
        if length < 2 || stop > end {
            self.anomalies.push(Anomaly::new(
                start,
                AnomalyKind::BadSequence {
                    length: u16::from(length),
                },
            ));
            return None;
        }
        // Offsets count from the prefix, present or not.
        let base = length_at - 2;
        let def = sequence(function);
        let label = match def {
            Some(d) => format!("{} {}", d.acronym, d.name),
            None => format!("Control sequence X'{function:02X}'"),
        };
        let mut part = Part::new(start..stop, Role::Sequence, label);
        if let Some(d) = def {
            part.def = PartDef::Sequence(d);
        } else {
            self.anomalies.push(Anomaly::new(
                start,
                AnomalyKind::UnknownSequence {
                    code: u16::from(function),
                },
            ));
        }
        let header = if chained {
            &INTRODUCER[2..]
        } else {
            INTRODUCER
        };
        let children = &mut part.children;
        let mut pos = self.fields(header, base, start, stop, children);
        if let Some(Value::Code { meaning, .. }) = children.last_mut().map(|p| &mut p.value) {
            *meaning = def.map(|d| d.name);
        }
        if let Some(d) = def {
            pos = self.fields(d.fields, base, pos, stop, children);
        }
        // Undefined parameters are ignored (p. 39).
        if pos < stop {
            children.push(Part::unparsed(pos..stop));
        }
        Some((part, function & 1 == 1))
    }
}

#[cfg(test)]
mod tests {
    use crate::anomaly::AnomalyKind;
    use crate::ebcdic::CodePage;
    use crate::index::Index;
    use crate::testutil::{SfBuilder, ebcdic};
    use crate::{Decoded, Role, decode};

    const PTX: [u8; 3] = [0xD3, 0xEE, 0x9B];

    fn decode_ptx(data: &[u8]) -> Decoded {
        let file = SfBuilder::new(PTX).data(data).build();
        let index = Index::build(&file);
        let d = decode(&file, &index.records[0], CodePage::Cp500);
        let leaves = d.leaves();
        assert!(
            leaves
                .windows(2)
                .all(|w| w[0].range.end == w[1].range.start)
        );
        assert_eq!(leaves.last().unwrap().range.end, file.len() as u64);
        d
    }

    /// Labels and values of the PTOCA parts, children indented.
    fn outline(d: &Decoded) -> Vec<String> {
        let data = d.parts.last().unwrap();
        assert_eq!(data.label, "PTOCAdat");
        let mut out = Vec::new();
        for p in &data.children {
            out.push(
                format!("{} {}", p.label, p.value_text())
                    .trim_end()
                    .to_owned(),
            );
            for c in &p.children {
                out.push(format!("  {} {}", c.label, c.value_text()));
            }
        }
        out
    }

    #[test]
    fn chained_sequences_then_text() {
        // AMB chained (X'D3') to AMI (X'C7') chained to SCFL (X'F0', ends the chain),
        // then code points, then TRN unchained.
        let mut data = vec![0x2B, 0xD3, 0x04, 0xD3, 0x01, 0x00];
        data.extend_from_slice(&[0x04, 0xC7, 0x00, 0x48, 0x03, 0xF0, 0x01]);
        data.extend_from_slice(&ebcdic("Hi")[..2]);
        data.extend_from_slice(&[0x2B, 0xD3, 0x04, 0xDA]);
        data.extend_from_slice(&ebcdic("Ok")[..2]);
        let d = decode_ptx(&data);
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        assert_eq!(
            outline(&d),
            [
                "AMB Absolute Move Baseline",
                "  PREFIX X'2B' Control Sequence Prefix",
                "  CLASS X'D3' PTOCA",
                "  LENGTH 4",
                "  TYPE X'D3' Absolute Move Baseline",
                "  DSPLCMNT 256",
                "AMI Absolute Move Inline",
                "  LENGTH 4",
                "  TYPE X'C7' Absolute Move Inline",
                "  DSPLCMNT 72",
                "SCFL Set Coded Font Local",
                "  LENGTH 3",
                "  TYPE X'F0' Set Coded Font Local",
                "  LID X'01'",
                "Text \"Hi\"",
                "TRN Transparent Data",
                "  PREFIX X'2B' Control Sequence Prefix",
                "  CLASS X'D3' PTOCA",
                "  LENGTH 4",
                "  TYPE X'DA' Transparent Data",
                "  TRNDATA \"Ok\"",
            ]
        );
        let roles: Vec<_> = d
            .parts
            .last()
            .unwrap()
            .children
            .iter()
            .map(|p| p.role)
            .collect();
        assert_eq!(
            roles,
            [
                Role::Sequence,
                Role::Sequence,
                Role::Sequence,
                Role::Text,
                Role::Sequence
            ]
        );
    }

    #[test]
    fn optional_and_extra_parameters() {
        // DIR without its optional width, then STC with its retired byte and one more.
        let data = [
            0x2B, 0xD3, 0x04, 0xE5, 0x00, 0x10, 0x06, 0x74, 0xFF, 0x08, 0x00, 0xAA,
        ];
        let d = decode_ptx(&data);
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let lines = outline(&d);
        assert!(lines.contains(&"  RLENGTH 16".to_owned()));
        assert!(lines.contains(&"  FRGCOLOR X'FF08' Color of medium".to_owned()));
        assert_eq!(lines.last().unwrap(), "  Unparsed 1 byte");
    }

    #[test]
    fn short_mandatory_parameter() {
        // AMI with length 3: DSPLCMNT is cut short.
        let d = decode_ptx(&[0x2B, 0xD3, 0x03, 0xC6, 0x01]);
        let kinds: Vec<_> = d.anomalies.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, [AnomalyKind::ShortField { name: "DSPLCMNT" }]);
    }

    #[test]
    fn unknown_function_type() {
        let d = decode_ptx(&[0x2B, 0xD3, 0x03, 0x02, 0xAA]);
        let kinds: Vec<_> = d.anomalies.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, [AnomalyKind::UnknownSequence { code: 0x02 }]);
        assert_eq!(outline(&d)[0], "Control sequence X'02'");
    }

    #[test]
    fn bad_length_leaves_the_rest_unparsed() {
        let mut data = vec![0x2B, 0xD3, 0x02, 0xD8];
        data.extend_from_slice(&[0x2B, 0xD3, 0x40, 0xDA, 0x00]);
        let d = decode_ptx(&data);
        let kinds: Vec<_> = d.anomalies.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, [AnomalyKind::BadSequence { length: 0x40 }]);
        assert_eq!(
            outline(&d),
            [
                "BLN Begin Line",
                "  PREFIX X'2B' Control Sequence Prefix",
                "  CLASS X'D3' PTOCA",
                "  LENGTH 2",
                "  TYPE X'D8' Begin Line",
                "Unparsed 5 bytes"
            ]
        );
    }

    #[test]
    fn chain_cut_by_the_end_of_data() {
        // An odd function type at the very end: the chain ends with the object (p. 36).
        let d = decode_ptx(&[0x2B, 0xD3, 0x02, 0xD9]);
        assert!(d.anomalies.is_empty());
        // One byte after an odd type is not a sequence.
        let d = decode_ptx(&[0x2B, 0xD3, 0x02, 0xD9, 0x05]);
        let kinds: Vec<_> = d.anomalies.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, [AnomalyKind::BadSequence { length: 5 }]);
    }
}
