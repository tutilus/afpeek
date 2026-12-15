//! GOCA graphics data: segments of drawing orders (GOCA ch. 7), in GADs, and the
//! GDD's self-identifying parameters (appendix A).
//!
//! GADs may carry partial segments (p. 188): their data is read as one stream
//! from the first GAD. An order may start in one segment and end in an appended
//! one (p. 76): the orders of a new segment and its appended segments are read as
//! a second stream over their data.

use std::ops::Range;

use super::stream::{Stream, Unit};
use super::{Part, Role};
use crate::anomaly::{Anomaly, AnomalyKind};
use crate::introducer::SfId;
use crate::registry::goca::{
    APPEND, BEGIN_SEGMENT, EXTENDED, Format, LONG_HEADER, gdd_parameter, order_def,
};
use crate::registry::syntax::SequenceDef;

const GAD: SfId = SfId([0xD3, 0xEE, 0xBB]);
const BSI: u8 = 0x70;
/// Bytes of the next GADs to read: enough for the next Begin Segment's flags.
const AHEAD: u64 = 14;

/// A segment, in the GAD stream.
struct Segment {
    bsi: Range<u64>,
    /// As declared by SEGL: it may run past the stream.
    data: Range<u64>,
    append: bool,
}

/// What ends the walk through the segments.
enum Stop {
    /// The stream ends after a segment.
    End,
    /// The stream ends inside a Begin Segment.
    Incomplete(u64),
    /// Not a Begin Segment, or its length cannot hold SEGL.
    Bad(u64, AnomalyKind),
}

impl super::Decoder<'_> {
    /// GDD data: self-identifying parameters, in long format (p. 181).
    pub(super) fn goca_descriptor(&mut self, range: Range<u64>) -> Vec<Part> {
        let mut out = Vec::new();
        let mut pos = range.start;
        while pos < range.end {
            let length = (pos + 1 < range.end).then(|| self.file[pos as usize + 1]);
            let stop = pos + 2 + length.map_or(0, u64::from);
            if length.is_none() || stop > range.end {
                self.anomalies.push(Anomaly::new(
                    pos,
                    AnomalyKind::BadSequence {
                        length: length.map_or(0, u16::from),
                    },
                ));
                out.push(Part::unparsed(pos..range.end));
                break;
            }
            let code = self.file[pos as usize];
            let def = gdd_parameter(code);
            let label = match def {
                Some(d) => label(d, u16::from(code)),
                None => format!("Parameter X'{code:02X}'"),
            };
            if def.is_none() {
                self.anomalies.push(Anomaly::new(
                    pos,
                    AnomalyKind::UnknownSequence {
                        code: u16::from(code),
                    },
                ));
            }
            let unit = Unit {
                def,
                label,
                header: LONG_HEADER,
                range: pos..stop,
            };
            out.push(self.unit(&unit, &range, range.start));
            pos = stop;
        }
        out
    }

    /// GAD data: its part of the segments, with their orders.
    pub(super) fn goca(&mut self, range: Range<u64>) -> Vec<Part> {
        let data = self.object_data(GAD, range, AHEAD);
        let stream = &data.stream;
        let here = data.here();
        let file_start = data.file_start();
        let to_file = |at: u64| file_start + at - here.start;
        let file = self.file;
        let byte = |at: u64| file[at as usize];
        let len = stream.len();

        // Segments, up to the first after the record.
        let mut segments = Vec::new();
        let mut at = 0;
        let stop = loop {
            if at >= len {
                break Stop::End;
            }
            if at >= here.end
                && segments
                    .last()
                    .is_some_and(|s: &Segment| s.bsi.start >= here.end)
            {
                break Stop::End;
            }
            let code = stream.uint(at, 1, byte).unwrap_or(0) as u8;
            if code != BSI {
                break Stop::Bad(
                    at,
                    AnomalyKind::UnknownSequence {
                        code: u16::from(code),
                    },
                );
            }
            let (Some(length), Some(flag2), Some(segl)) = (
                stream.uint(at + 1, 1, byte),
                stream.uint(at + 7, 1, byte),
                stream.uint(at + 8, 2, byte),
            ) else {
                break Stop::Incomplete(at);
            };
            if length < 8 {
                break Stop::Bad(
                    at,
                    AnomalyKind::BadSequence {
                        length: length as u16,
                    },
                );
            }
            let bsi = at..at + 2 + length;
            let data = bsi.end..bsi.end + segl;
            at = data.end;
            segments.push(Segment {
                bsi,
                data,
                // APP, bits 5–6 of FLAG2 (p. 75).
                append: (flag2 >> 1) as u8 & 0b11 == APPEND,
            });
        };

        let mut out = Vec::new();
        let mut first = 0;
        while first < segments.len() {
            // A chain: a segment and the segments appended to it.
            let mut end = first + 1;
            while end < segments.len() && segments[end].append {
                end += 1;
            }
            let chain = &segments[first..end];
            let chain_end = chain.last().map_or(0, |s| s.data.end);
            // Its data is complete and no appended segment may follow.
            let closed = chain_end <= len
                && match segments.get(end) {
                    Some(_) => true,
                    None => match stop {
                        Stop::End => data.last && chain_end == len,
                        Stop::Bad(..) => true,
                        Stop::Incomplete(_) => data.last,
                    },
                };
            let begin = chain[0].bsi.start;
            if begin < here.end && chain_end.min(len) > here.start {
                let parts = self.chain(chain, first, &data, closed);
                out.extend(parts);
            }
            first = end;
        }

        match stop {
            Stop::End => {}
            Stop::Incomplete(at) if at < here.end => {
                let from = at.max(here.start);
                let mut part = Part::unparsed(to_file(from)..to_file(here.end));
                part.label = "Incomplete Begin Segment".into();
                if data.last && at >= here.start {
                    self.anomalies.push(Anomaly::new(
                        to_file(at),
                        AnomalyKind::BadSequence { length: 0 },
                    ));
                }
                out.push(part);
            }
            Stop::Bad(at, kind) if at < here.end => {
                let from = at.max(here.start);
                out.push(Part::unparsed(to_file(from)..to_file(here.end)));
                if at >= here.start {
                    self.anomalies.push(Anomaly::new(to_file(at), kind));
                }
            }
            Stop::Incomplete(_) | Stop::Bad(..) => {}
        }
        out
    }

    /// The parts of a chain of segments that lie in the record: one per segment,
    /// holding its Begin Segment and orders. `number`: the first one's index.
    fn chain(
        &mut self,
        chain: &[Segment],
        number: usize,
        data: &super::stream::ObjectData,
        closed: bool,
    ) -> Vec<Part> {
        let stream = &data.stream;
        let here = data.here();
        let file_start = data.file_start();
        let to_file = |at: u64| file_start + at - here.start;
        let len = stream.len();
        let file = self.file;
        // The orders' stream maps to the GAD stream, which maps to the file.
        let byte = |at: u64| stream.map(at).map_or(0, |f| file[f as usize]);

        // The orders' stream: the segments' data, as far as the GAD stream goes.
        let pieces: Vec<_> = chain
            .iter()
            .map(|s| s.data.start.min(len)..s.data.end.min(len))
            .collect();
        let orders = Stream::new(pieces);
        let orders_len = orders.len();
        // Per segment in the record: its part, and its window in the orders' stream
        // with the file offset where that window starts.
        let mut parts = Vec::new();
        let mut windows = Vec::new();
        for (i, s) in chain.iter().enumerate() {
            let end = s.data.end.min(len);
            if s.bsi.start >= here.end || end <= here.start {
                continue;
            }
            let shown = s.bsi.start.max(here.start)..end.min(here.end);
            let mut name = format!("Segment {}", number + i + 1);
            match (s.bsi.start >= here.start, s.data.end <= here.end) {
                (false, false) => name.push_str(" (continued, continues)"),
                (false, true) => name.push_str(" (continued)"),
                (true, false) => name.push_str(" (continues)"),
                (true, true) => {}
            }
            let mut part = Part::new(to_file(shown.start)..to_file(shown.end), Role::Group, name);
            if s.bsi.end > here.start {
                let unit = Unit {
                    def: Some(&BEGIN_SEGMENT),
                    label: label(&BEGIN_SEGMENT, u16::from(BSI)),
                    header: LONG_HEADER,
                    range: s.bsi.clone(),
                };
                part.children.push(self.unit(&unit, &here, file_start));
            }
            // Reported in the last GAD, where the data runs out.
            if data.last && s.data.end > len {
                let segl = s.data.end - s.data.start;
                self.anomalies.push(Anomaly::new(
                    part.range.start,
                    AnomalyKind::BadSequence {
                        length: u16::try_from(segl).unwrap_or(u16::MAX),
                    },
                ));
            }
            let seen = s.data.start.max(here.start)..end.min(here.end);
            if seen.start < seen.end {
                let offset = orders.starts[i] + (seen.start - s.data.start.min(len));
                let window = offset..offset + (seen.end - seen.start);
                windows.push((parts.len(), window, to_file(seen.start)));
            }
            parts.push(part);
        }
        let Some(last_window) = windows.last().map(|w| w.1.end) else {
            return parts;
        };

        let mut at = 0;
        while at < orders_len && at < last_window {
            let code = orders.uint(at, 1, byte).unwrap_or(0) as u8;
            let format = Format::of(code);
            let header = format.header_len();
            let (key, total) = match format {
                Format::Fixed1 => (Some(u16::from(code)), Some(1)),
                Format::Fixed2 => (Some(u16::from(code)), Some(2)),
                Format::Long => (
                    Some(u16::from(code)),
                    orders.uint(at + 1, 1, byte).map(|n| header + n),
                ),
                Format::Extended => (
                    orders
                        .uint(at + 1, 1, byte)
                        .map(|q| u16::from(EXTENDED) << 8 | q as u16),
                    orders.uint(at + 2, 2, byte).map(|n| header + n),
                ),
            };
            let (Some(key), Some(total)) = (key, total) else {
                // The data ends inside the order's header.
                let unit = at..orders_len;
                for (p, window, start) in &windows {
                    if unit.start < window.end && window.start < unit.end {
                        let from = unit.start.max(window.start);
                        let to = window.end;
                        let file_from = start + (from - window.start);
                        let mut part = Part::unparsed(file_from..start + (to - window.start));
                        part.label = "Incomplete order".into();
                        if closed && window.end >= orders_len && unit.start >= window.start {
                            self.anomalies.push(Anomaly::new(
                                file_from,
                                AnomalyKind::BadSequence { length: 0 },
                            ));
                        }
                        parts[*p].children.push(part);
                    }
                }
                break;
            };
            let unit = at..at + total;
            let def = order_def(key);
            let unit = Unit {
                def,
                label: match def {
                    Some(d) => label(d, key),
                    None if format == Format::Extended => format!("Order X'{key:04X}'"),
                    None => format!("Order X'{key:02X}'"),
                },
                header: format.header(),
                range: unit,
            };
            for (p, window, start) in &windows {
                if unit.range.start >= window.end || window.start >= unit.range.end {
                    continue;
                }
                let part = self.unit(&unit, window, *start);
                if def.is_none() && unit.range.start >= window.start {
                    self.anomalies.push(Anomaly::new(
                        part.range.start,
                        AnomalyKind::UnknownSequence { code: key },
                    ));
                }
                // Reported where the chain's data runs out.
                if closed && unit.range.end > orders_len && window.end >= orders_len {
                    let length = total - header;
                    self.anomalies.push(Anomaly::new(
                        part.range.start,
                        AnomalyKind::BadSequence {
                            length: u16::try_from(length).unwrap_or(u16::MAX),
                        },
                    ));
                }
                parts[*p].children.push(part);
            }
            at = unit.range.end;
        }
        parts
    }
}

/// "GLINE Line at Given Position", or "X'71' End Segment" without acronym.
fn label(def: &SequenceDef, code: u16) -> String {
    match (def.acronym, code) {
        ("", c) if c > 0xFF => format!("X'{c:04X}' {}", def.name),
        ("", c) => format!("X'{c:02X}' {}", def.name),
        (a, _) => format!("{a} {}", def.name),
    }
}

#[cfg(test)]
mod tests {
    use crate::anomaly::AnomalyKind;
    use crate::ebcdic::CodePage;
    use crate::index::Index;
    use crate::testutil::{NOP, SfBuilder};
    use crate::{Decoded, decode_in};

    const GAD: [u8; 3] = [0xD3, 0xEE, 0xBB];
    const GDD: [u8; 3] = [0xD3, 0xA6, 0xBB];

    const GSCOL: [u8; 2] = [0x0A, 0x02];
    /// From (1, 2) to (3, 4).
    const GLINE: [u8; 10] = [0xC1, 0x08, 0x00, 0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04];
    const GEAR: [u8; 2] = [0x60, 0x00];

    /// A Begin Segment for `segl` bytes of orders; APP (FLAG2 bits 5–6) set to
    /// B'11' if `append`.
    fn bsi(segl: usize, append: bool) -> Vec<u8> {
        let segl = (segl as u16).to_be_bytes();
        let flag2 = if append { 0x06 } else { 0x00 };
        vec![
            0x70, 0x0C, 0, 0, 0, 1, 0x00, flag2, segl[0], segl[1], 0, 0, 0, 0,
        ]
    }

    fn segment(orders: &[&[u8]], append: bool) -> Vec<u8> {
        let data = orders.concat();
        let mut s = bsi(data.len(), append);
        s.extend(data);
        s
    }

    /// `data` split into GADs at `cuts`, followed by a NOP; decodes each GAD.
    fn gads(data: &[u8], cuts: &[usize]) -> Vec<Decoded> {
        let mut file = Vec::new();
        let mut from = 0;
        for &cut in cuts.iter().chain([&data.len()]) {
            file.extend(SfBuilder::new(GAD).data(&data[from..cut]).build());
            from = cut;
        }
        file.extend(SfBuilder::new(NOP).build());
        let index = Index::build(&file);
        (0..=cuts.len()).map(|i| decode(&file, &index, i)).collect()
    }

    /// Decodes record `i`, checking that the parts cover it exactly.
    fn decode(file: &[u8], index: &Index, i: usize) -> Decoded {
        let d = decode_in(file, &index.records, i, CodePage::Cp500);
        let leaves = d.leaves();
        assert!(
            leaves
                .windows(2)
                .all(|w| w[0].range.end == w[1].range.start)
        );
        assert_eq!(leaves.last().unwrap().range.end, index.records[i].end());
        for (_, p) in d.flatten() {
            if let (Some(first), Some(last)) = (p.children.first(), p.children.last()) {
                assert_eq!(
                    (first.range.start, last.range.end),
                    (p.range.start, p.range.end),
                    "{}",
                    p.label
                );
            }
        }
        d
    }

    /// Labels of the GOCA data's parts down to `depth`, indented, with values.
    fn outline(d: &Decoded, depth: usize) -> Vec<String> {
        d.flatten()
            .into_iter()
            .skip_while(|(_, p)| !p.label.starts_with("GOCA"))
            .skip(1)
            .filter(|&(level, _)| level >= 1 && level <= depth)
            .map(|(level, p)| {
                format!("{}{} {}", "  ".repeat(level - 1), p.label, p.value_text())
                    .trim_end()
                    .to_owned()
            })
            .collect()
    }

    fn kinds(d: &Decoded) -> Vec<AnomalyKind> {
        d.anomalies.iter().map(|a| a.kind).collect()
    }

    #[test]
    fn segment_with_orders() {
        let data = segment(&[&GSCOL, &GLINE, &[0x00]], false);
        let d = &gads(&data, &[])[0];
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        assert_eq!(
            outline(d, 4),
            [
                "Segment 1",
                "  BSI Begin Segment",
                "    CODE X'70' Begin Segment",
                "    LENGTH 12",
                "    NAME 1",
                "    FLAG1 X'00'",
                "    FLAG2 X'00'",
                "    SEGL 13",
                "    P/SNAME \"····\"",
                "  GSCOL Set Color",
                "    CODE X'0A' Set Color",
                "    COL X'02' Red",
                "  GLINE Line at Given Position",
                "    CODE X'C1' Line at Given Position",
                "    LENGTH 8",
                "    Point 0",
                "      XPOS 1",
                "      YPOS 2",
                "    Point 1",
                "      XPOS 3",
                "      YPOS 4",
                "  GNOP1 No-Operation",
                "    CODE X'00' No-Operation",
            ]
        );
    }

    #[test]
    fn segment_split_over_gads() {
        // Cut inside SEGL, then between XPOS and YPOS of point 1.
        let mut data = segment(&[&GSCOL, &GLINE], false);
        data.extend(segment(&[&GEAR], false));
        let d = gads(&data, &[9, 24]);
        assert!(d.iter().all(|d| d.anomalies.is_empty()));
        assert_eq!(
            outline(&d[0], 2),
            ["Segment 1 (continues)", "  BSI Begin Segment (continues)",]
        );
        assert_eq!(
            outline(&d[1], 4),
            [
                "Segment 1 (continued, continues)",
                "  BSI Begin Segment (continued)",
                "    SEGL (continued) 1 byte",
                "    P/SNAME \"····\"",
                "  GSCOL Set Color",
                "    CODE X'0A' Set Color",
                "    COL X'02' Red",
                "  GLINE Line at Given Position (continues)",
                "    CODE X'C1' Line at Given Position",
                "    LENGTH 8",
                "    Point 0",
                "      XPOS 1",
                "      YPOS 2",
                "    Point 1 (continues)",
                "      XPOS 3",
            ]
        );
        assert_eq!(
            outline(&d[2], 4),
            [
                "Segment 1 (continued)",
                "  GLINE Line at Given Position (continued)",
                "    Point 1 (continued)",
                "      YPOS 4",
                "Segment 2",
                "  BSI Begin Segment",
                "    CODE X'70' Begin Segment",
                "    LENGTH 12",
                "    NAME 1",
                "    FLAG1 X'00'",
                "    FLAG2 X'00'",
                "    SEGL 2",
                "    P/SNAME \"····\"",
                "  GEAR End Area",
                "    CODE X'60' End Area",
                "    LENGTH 0",
            ]
        );
    }

    #[test]
    fn order_completed_in_an_appended_segment() {
        // GLINE cut inside YPOS of point 0, then a segment appended to the first.
        let mut data = segment(&[&GSCOL, &GLINE[..5]], false);
        data.extend(segment(&[&GLINE[5..], &GEAR], true));
        let d = &gads(&data, &[])[0];
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let lines = outline(d, 4);
        let first = lines.iter().position(|l| l == "Segment 2").unwrap();
        assert_eq!(
            lines[..first]
                .iter()
                .filter(|l| !l.starts_with("    "))
                .collect::<Vec<_>>(),
            [
                "Segment 1",
                "  BSI Begin Segment",
                "  GSCOL Set Color",
                "  GLINE Line at Given Position (continues)",
            ]
        );
        assert_eq!(
            lines[first - 3..first],
            [
                "    Point 0 (continues)",
                "      XPOS 1",
                "      YPOS (continues) 1 byte",
            ]
        );
        assert_eq!(
            lines[first..]
                .iter()
                .filter(|l| !l.starts_with("    ")
                    || l.starts_with("    Point")
                    || l.starts_with("     "))
                .collect::<Vec<_>>(),
            [
                "Segment 2",
                "  BSI Begin Segment",
                "  GLINE Line at Given Position (continued)",
                "    Point 0 (continued)",
                "      YPOS (continued) 1 byte",
                "    Point 1",
                "      XPOS 3",
                "      YPOS 4",
                "  GEAR End Area",
            ]
        );
        // FLAG2 shows APP.
        assert!(
            lines.contains(&"    FLAG2 X'06' Append the data to the existing segment".to_owned())
        );
    }

    #[test]
    fn any_cut_decodes_cleanly() {
        let mut data = segment(&[&GSCOL, &GLINE[..5]], false);
        data.extend(segment(&[&GLINE[5..], &GEAR], true));
        data.extend(segment(&[&[0x00], &GLINE], false));
        for a in 1..data.len() {
            for b in a + 1..data.len() {
                for d in gads(&data, &[a, b]) {
                    assert!(d.anomalies.is_empty(), "{a} {b}: {:?}", d.anomalies);
                }
            }
        }
    }

    #[test]
    fn order_cut_by_a_new_segment() {
        let mut data = segment(&[&GLINE[..5]], false);
        data.extend(segment(&[&GEAR], false));
        let d = &gads(&data, &[])[0];
        assert_eq!(kinds(d), [AnomalyKind::BadSequence { length: 8 }]);
    }

    #[test]
    fn order_cut_by_the_last_gad() {
        let mut data = segment(&[&GSCOL, &GLINE], false);
        data.truncate(data.len() - 3);
        let d = gads(&data, &[16]);
        assert!(d[0].anomalies.is_empty());
        assert_eq!(kinds(&d[1]), [AnomalyKind::BadSequence { length: 12 }]);
    }

    #[test]
    fn unknown_orders_are_skipped_by_their_format() {
        // Long X'C9', fixed 2-byte X'09', extended X'FE01'.
        let data = segment(
            &[
                &[0xC9, 0x02, 0xAA, 0xBB],
                &[0x09, 0xCC],
                &[0xFE, 0x01, 0x00, 0x01, 0xDD],
                &GEAR,
            ],
            false,
        );
        let d = &gads(&data, &[])[0];
        assert_eq!(
            kinds(d),
            [
                AnomalyKind::UnknownSequence { code: 0xC9 },
                AnomalyKind::UnknownSequence { code: 0x09 },
                AnomalyKind::UnknownSequence { code: 0xFE01 },
            ]
        );
        let lines = outline(d, 2);
        assert_eq!(
            lines[2..],
            [
                "  Order X'C9'",
                "  Order X'09'",
                "  Order X'FE01'",
                "  GEAR End Area",
            ]
        );
    }

    #[test]
    fn data_that_is_not_a_segment() {
        let mut data = segment(&[&GEAR], false);
        data.extend_from_slice(&[0x11, 0x02, 0x01, 0x00]);
        let d = &gads(&data, &[])[0];
        assert_eq!(kinds(d), [AnomalyKind::UnknownSequence { code: 0x11 }]);
        assert_eq!(outline(d, 1).last().unwrap(), "Unparsed 4 bytes");
    }

    #[test]
    fn segment_cut_short_by_the_last_gad() {
        let mut data = bsi(20, false);
        data.extend_from_slice(&GEAR);
        let d = &gads(&data, &[])[0];
        assert_eq!(kinds(d), [AnomalyKind::BadSequence { length: 20 }]);
    }

    #[test]
    fn incomplete_point() {
        // GLINE with 6 bytes of data: the second point has no YPOS.
        let data = segment(&[&GLINE[..2], &[0, 1, 0, 2, 0, 3]], false);
        let mut data = data;
        data[15] = 6;
        let d = &gads(&data, &[])[0];
        assert_eq!(kinds(d), [AnomalyKind::ShortField { name: "YPOS" }]);
    }

    #[test]
    fn descriptor_parameters() {
        let mut data = vec![0xF6, 18, 0x50, 0, 0, 0, 0x09, 0x60, 0x09, 0x60, 0, 0];
        data.extend_from_slice(&[0, 0, 0x04, 0x6E, 0xFF, 0xFF, 0x02, 0xF4]);
        data.extend_from_slice(&[0x99, 1, 0xAA]);
        data.extend_from_slice(&[0x21, 9, 0]);
        let file = SfBuilder::new(GDD).data(&data).build();
        let index = Index::build(&file);
        let d = decode(&file, &index, 0);
        assert_eq!(
            kinds(&d),
            [
                AnomalyKind::UnknownSequence { code: 0x99 },
                AnomalyKind::BadSequence { length: 9 },
            ]
        );
        let lines = outline(&d, 2);
        assert_eq!(lines[0], "X'F6' Window Specification");
        assert!(lines.contains(&"  XRWIND 1134".to_owned()));
        assert!(lines.contains(&"  YBWIND -1".to_owned()));
        assert_eq!(
            lines[lines.len() - 5..lines.len() - 1],
            [
                "Parameter X'99'",
                "  CODE X'99'",
                "  LENGTH 1",
                "  Unparsed 1 byte",
            ]
        );
        assert_eq!(outline(&d, 1).last().unwrap(), "Unparsed 3 bytes");
    }
}
