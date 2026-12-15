//! IOCA Image Segment: self-defining fields (IOCA ch. 5), in the IDD (appendix D)
//! or in IPDs. An Image Segment may be split anywhere over consecutive IPDs
//! (p. 165): an IPD's fields are found by walking the segment from the first IPD.

use std::ops::Range;

use super::Part;
use super::stream::{Stream, Unit};
use crate::anomaly::{Anomaly, AnomalyKind};
use crate::introducer::SfId;
use crate::registry::ioca::{EXTENDED, EXTENDED_HEADER, IDD, LONG_HEADER, sdf_def};

const IPD: SfId = SfId([0xD3, 0xEE, 0xFB]);
/// Code of End Segment: what follows it is ignored (p. 165).
const END_SEGMENT: u16 = 0x71;

impl super::Decoder<'_> {
    /// IDD data: the Image Presentation Space, then self-defining fields.
    pub(super) fn ioca_descriptor(&mut self, range: Range<u64>) -> Vec<Part> {
        let mut out = Vec::new();
        let pos = self.fields(IDD, range.start, range.start, range.end, &mut out);
        let stream = Stream::new(std::iter::once(pos..range.end).collect());
        self.sdfs(&stream, 0, true, &mut out);
        out
    }

    /// IPD data: its part of the Image Segment.
    pub(super) fn ioca(&mut self, range: Range<u64>) -> Vec<Part> {
        // A field header may continue in the next IPDs: up to 4 bytes.
        let data = self.object_data(IPD, range, 4);
        let mut out = Vec::new();
        self.sdfs(&data.stream, data.index, data.last, &mut out);
        out
    }

    /// The self-defining fields of `stream` that overlap its piece `index`, which
    /// is the record decoded. `last`: no more data follows the stream.
    fn sdfs(&mut self, stream: &Stream, index: usize, last: bool, out: &mut Vec<Part>) {
        let file = self.file;
        let byte = |at: u64| file[at as usize];
        let piece = stream.pieces[index].clone();
        let here = stream.span(index);
        let to_file = |at: u64| piece.start + at - here.start;
        let mut at = 0;
        let mut ended = false;
        while at < here.end {
            if ended {
                let from = at.max(here.start);
                let mut part = Part::unparsed(to_file(from)..piece.end);
                part.label = "Ignored after End Segment".into();
                out.push(part);
                return;
            }
            // Code and length: one byte each, or two for the extended format.
            let extended = stream.uint(at, 1, byte) == Some(u64::from(EXTENDED));
            let (header, size) = if extended { (4, 2) } else { (2, 1) };
            let (Some(code), Some(length)) = (
                stream.uint(at, size, byte),
                stream.uint(at + size, size, byte),
            ) else {
                // The stream ends inside a header.
                if at >= here.start {
                    let mut part = Part::unparsed(to_file(at)..piece.end);
                    part.label = "Incomplete self-defining field".into();
                    if last {
                        self.anomalies.push(Anomaly::new(
                            to_file(at),
                            AnomalyKind::BadSequence { length: 0 },
                        ));
                    }
                    out.push(part);
                }
                return;
            };
            let code = code as u16;
            let unit = at..at + header + length;
            if unit.end > here.start {
                let def = sdf_def(code);
                let label = match def {
                    Some(d) if extended => format!("X'{code:04X}' {}", d.name),
                    Some(d) => format!("X'{code:02X}' {}", d.name),
                    None if extended => format!("Self-defining field X'{code:04X}'"),
                    None => format!("Self-defining field X'{code:02X}'"),
                };
                let unit = Unit {
                    def,
                    label,
                    header: if extended {
                        EXTENDED_HEADER
                    } else {
                        LONG_HEADER
                    },
                    range: unit.clone(),
                };
                let part = self.unit(&unit, &here, piece.start);
                // Reported once, where the field starts.
                if def.is_none() && unit.range.start >= here.start {
                    self.anomalies.push(Anomaly::new(
                        part.range.start,
                        AnomalyKind::UnknownSequence { code },
                    ));
                }
                // Reported in the last record of the segment, where the data runs out.
                if last && unit.range.end > stream.len() {
                    self.anomalies.push(Anomaly::new(
                        part.range.start,
                        AnomalyKind::BadSequence {
                            length: u16::try_from(length).unwrap_or(u16::MAX),
                        },
                    ));
                }
                out.push(part);
            }
            ended = code == END_SEGMENT;
            at = unit.end;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::anomaly::AnomalyKind;
    use crate::ebcdic::CodePage;
    use crate::index::Index;
    use crate::testutil::{NOP, SfBuilder};
    use crate::{Decoded, decode_in};

    const IPD: [u8; 3] = [0xD3, 0xEE, 0xFB];
    const IDD: [u8; 3] = [0xD3, 0xA6, 0xFB];

    /// A segment: Begin Segment, Begin Image Content, Image Size, Image Data with
    /// 12 bytes, End Image Content, End Segment.
    fn segment() -> Vec<u8> {
        let mut s = vec![0x70, 0x00, 0x91, 0x01, 0xFF];
        s.extend_from_slice(&[
            0x94, 0x09, 0x00, 0x00, 0x60, 0x00, 0x60, 0x00, 0x20, 0x00, 0x10,
        ]);
        s.extend_from_slice(&[0xFE, 0x92, 0x00, 0x0C]);
        s.extend_from_slice(&[0xAA; 12]);
        s.extend_from_slice(&[0x93, 0x00, 0x71, 0x00]);
        s
    }

    /// `data` split into IPDs at `cuts`, followed by a NOP; decodes each IPD.
    fn ipds(data: &[u8], cuts: &[usize]) -> Vec<Decoded> {
        let mut file = Vec::new();
        let mut from = 0;
        for &cut in cuts.iter().chain([&data.len()]) {
            file.extend(SfBuilder::new(IPD).data(&data[from..cut]).build());
            from = cut;
        }
        file.extend(SfBuilder::new(NOP).build());
        let index = Index::build(&file);
        (0..=cuts.len())
            .map(|i| {
                let d = decode_in(&file, &index.records, i, CodePage::Cp500);
                let leaves = d.leaves();
                assert!(
                    leaves
                        .windows(2)
                        .all(|w| w[0].range.end == w[1].range.start)
                );
                assert_eq!(leaves.last().unwrap().range.end, index.records[i].end());
                d
            })
            .collect()
    }

    /// Top-level IOCA parts, with the labels of their children.
    fn outline(d: &Decoded) -> Vec<String> {
        let data = d.parts.last().unwrap();
        data.children
            .iter()
            .map(|p| {
                let children: Vec<_> = p
                    .children
                    .iter()
                    .map(|c| format!("{}={}", c.label, c.value_text()))
                    .collect();
                format!("{}: {}", p.label, children.join(" "))
            })
            .collect()
    }

    #[test]
    fn whole_segment_in_one_ipd() {
        let d = &ipds(&segment(), &[])[0];
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        assert_eq!(
            outline(d),
            [
                "X'70' Begin Segment: ID=X'70' Begin Segment LENGTH=0",
                "X'91' Begin Image Content: ID=X'91' Begin Image Content LENGTH=1 OBJTYPE=X'FF' IOCA image object",
                "X'94' Image Size: ID=X'94' Image Size LENGTH=9 UNITBASE=X'00' 10 inches HRESOL=96 VRESOL=96 HSIZE=32 VSIZE=16",
                "X'FE92' Image Data: ID=X'FE92' Image Data LENGTH=12 DATA=12 bytes",
                "X'93' End Image Content: ID=X'93' End Image Content LENGTH=0",
                "X'71' End Segment: ID=X'71' End Segment LENGTH=0",
            ]
        );
    }

    #[test]
    fn segment_split_inside_fields() {
        // Cut inside the Image Size parameters, then inside the Image Data header,
        // then inside its data.
        let d = ipds(&segment(), &[9, 18, 26]);
        assert!(
            d.iter().all(|d| d.anomalies.is_empty()),
            "{:?}",
            d[0].anomalies
        );
        // Image Size is at 5..16 (HRESOL at 8..10), Image Data at 16..32 (LENGTH
        // at 18..20, DATA from 20).
        assert_eq!(
            outline(&d[0]),
            [
                "X'70' Begin Segment: ID=X'70' Begin Segment LENGTH=0",
                "X'91' Begin Image Content: ID=X'91' Begin Image Content LENGTH=1 OBJTYPE=X'FF' IOCA image object",
                "X'94' Image Size (continues): ID=X'94' Image Size LENGTH=9 UNITBASE=X'00' 10 inches HRESOL (continues)=1 byte",
            ]
        );
        assert_eq!(
            outline(&d[1]),
            [
                "X'94' Image Size (continued): HRESOL (continued)=1 byte VRESOL=96 HSIZE=32 VSIZE=16",
                "X'FE92' Image Data (continues): ID=X'FE92' Image Data",
            ]
        );
        assert_eq!(
            outline(&d[2]),
            ["X'FE92' Image Data (continued, continues): LENGTH=12 DATA (continues)=6 bytes"]
        );
        assert_eq!(
            outline(&d[3]),
            [
                "X'FE92' Image Data (continued): DATA (continued)=6 bytes",
                "X'93' End Image Content: ID=X'93' End Image Content LENGTH=0",
                "X'71' End Segment: ID=X'71' End Segment LENGTH=0",
            ]
        );
    }

    #[test]
    fn segment_cut_short_is_reported_in_its_last_ipd() {
        let mut data = segment();
        data.truncate(25);
        let d = ipds(&data, &[20]);
        assert!(d[0].anomalies.is_empty());
        let kinds: Vec<_> = d[1].anomalies.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, [AnomalyKind::BadSequence { length: 12 }]);
    }

    #[test]
    fn data_after_end_segment_is_ignored() {
        let mut data = segment();
        data.extend_from_slice(&[0x01, 0x02]);
        let d = &ipds(&data, &[])[0];
        assert!(d.anomalies.is_empty());
        assert_eq!(outline(d).last().unwrap(), "Ignored after End Segment: ");
    }

    #[test]
    fn unknown_code_is_skipped_by_its_length() {
        let data = [0x70, 0x00, 0x99, 0x02, 0x01, 0x02, 0x71, 0x00];
        let d = &ipds(&data, &[])[0];
        let kinds: Vec<_> = d.anomalies.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, [AnomalyKind::UnknownSequence { code: 0x99 }]);
        assert_eq!(
            outline(d)[1],
            "Self-defining field X'99': ID=X'99' LENGTH=2 Unparsed=2 bytes"
        );
        assert_eq!(outline(d).len(), 3);
    }

    #[test]
    fn descriptor_fields() {
        let data = [
            0x00, 0x02, 0xD0, 0x02, 0xD0, 0x00, 0x78, 0x00, 0x50, 0xF7, 0x02, 0x01, 0x0B,
        ];
        let file = SfBuilder::new(IDD).data(&data).build();
        let index = Index::build(&file);
        let d = decode_in(&file, &index.records, 0, CodePage::Cp500);
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let labels: Vec<_> = d
            .parts
            .last()
            .unwrap()
            .children
            .iter()
            .map(|p| p.label.to_string())
            .collect();
        assert_eq!(
            labels,
            [
                "UNITBASE",
                "XRESOL",
                "YRESOL",
                "XSIZE",
                "YSIZE",
                "X'F7' IOCA Function Set Identification"
            ]
        );
        let fs = &d.parts.last().unwrap().children[5].children[3];
        assert_eq!(fs.value_text(), "X'0B' Function Set 11");
    }
}
