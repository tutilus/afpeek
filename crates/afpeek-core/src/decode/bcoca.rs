//! BCOCA bar code data (BCOCA ch. 4, appendix B): the BDD carries a Bar Code
//! Symbol Descriptor and triplets, each BDA the data of one symbol. A BDA's
//! special-function parameters depend on the bar code type and modifier of the
//! object's BDD, found by looking back from the BDA.

use std::ops::Range;

use super::{Part, PartDef, Role};
use crate::anomaly::{Anomaly, AnomalyKind};
use crate::introducer::{SfId, SfLayout};
use crate::registry::bcoca::{BSA, BSD, DATA, SpecialFunctions, special_functions};
use crate::registry::syntax::{Len, SequenceDef};
use crate::registry::{SfCategory, SfType};

const BDD: SfId = SfId([0xD3, 0xA6, 0xEB]);
/// Object Environment Group: it holds the BDD, between BBC and the BDAs.
const OEG: SfCategory = SfCategory(0xC7);
/// Bytes of the BSD that give the bar code type and modifier (p. 31).
const TYPE: usize = 12;

impl super::Decoder<'_> {
    /// BDD data: the BSD, then triplets (p. 176).
    pub(super) fn bcoca_descriptor(&mut self, range: Range<u64>) -> Vec<Part> {
        let mut out = Vec::new();
        let end = self.structure(&BSD, range.clone(), &mut out);
        self.triplets(end, range.end, &mut out);
        out
    }

    /// BDA data: the BSA, with the special functions of the object's bar code type.
    pub(super) fn bcoca(&mut self, range: Range<u64>) -> Vec<Part> {
        let mut part = Part::new(range.clone(), Role::Sequence, label(&BSA));
        part.def = PartDef::Sequence(&BSA);
        let children = &mut part.children;
        let mut pos = self.fields(BSA.fields, range.start, range.start, range.end, children);
        let special = self
            .bar_code_type()
            .and_then(|(ty, modifier)| special_functions(ty, modifier));
        if let Some(s) = special.filter(|_| pos < range.end) {
            let (sf, after) = self.special_functions(s, range.start, pos, range.end);
            children.push(sf);
            pos = after;
        }
        if pos < range.end {
            self.fields(std::slice::from_ref(&DATA), pos, pos, range.end, children);
        }
        vec![part]
    }

    /// A data structure with fixed fields at the start of `range`, as a part;
    /// returns where it ends.
    fn structure(
        &mut self,
        def: &'static SequenceDef,
        range: Range<u64>,
        out: &mut Vec<Part>,
    ) -> u64 {
        let size = def.fields.last().map_or(0, |f| match f.len {
            Len::Fixed(n) => f.offset + n,
            Len::Rest => 0,
        });
        let end = (range.start + u64::from(size)).min(range.end);
        let mut part = Part::new(range.start..end, Role::Sequence, label(def));
        part.def = PartDef::Sequence(def);
        self.fields(
            def.fields,
            range.start,
            range.start,
            end,
            &mut part.children,
        );
        out.push(part);
        end
    }

    /// The special functions of `s` from `from`, offsets counted from `base`, the
    /// BSA's start; returns the part and where it ends.
    fn special_functions(
        &mut self,
        s: &'static SpecialFunctions,
        base: u64,
        from: u64,
        end: u64,
    ) -> (Part, u64) {
        let mut children = Vec::new();
        let mut pos = self.fields(s.def.fields, base, from, end, &mut children);
        for c in s.counted {
            if pos >= end {
                self.anomalies.push(Anomaly::new(
                    end,
                    AnomalyKind::ShortField {
                        name: c.length.name,
                    },
                ));
                break;
            }
            let after = self.fields(
                std::slice::from_ref(&c.length),
                pos,
                pos,
                end,
                &mut children,
            );
            let size = after - pos;
            if size < u64::from(c.data.offset) {
                pos = after;
                break;
            }
            let count = self
                .bytes(&(pos..after))
                .iter()
                .fold(0u64, |n, &b| n << 8 | u64::from(b));
            let stop = after + count;
            if stop > end {
                self.anomalies.push(Anomaly::new(
                    after,
                    AnomalyKind::ShortField { name: c.data.name },
                ));
                children.push(Part::unparsed(after..end));
                pos = end;
                break;
            }
            if count > 0 {
                self.fields(
                    std::slice::from_ref(&c.data),
                    pos,
                    after,
                    stop,
                    &mut children,
                );
            }
            pos = stop;
        }
        let mut part = Part::new(from..pos, Role::Sequence, s.def.name);
        part.def = PartDef::Sequence(&s.def);
        part.children = children;
        (part, pos)
    }

    /// Type and modifier from the BDD of the current BDA's object: the nearest
    /// before it, within the object.
    fn bar_code_type(&self) -> Option<(u8, u8)> {
        for rec in self.records[..self.current].iter().rev() {
            if rec.id == BDD {
                let data = SfLayout::compute(self.file, rec).0.data;
                let at = data.start as usize + TYPE;
                return (data.end as usize >= at + 2).then(|| (self.file[at], self.file[at + 1]));
            }
            // The Begin of the object, or of anything else: no BDD.
            if SfType::of(rec.id) == SfType::Begin && SfCategory::of(rec.id) != OEG {
                return None;
            }
        }
        None
    }
}

/// "BSD Bar Code Symbol Descriptor".
fn label(def: &SequenceDef) -> String {
    format!("{} {}", def.acronym, def.name)
}

#[cfg(test)]
mod tests {
    use crate::anomaly::AnomalyKind;
    use crate::ebcdic::CodePage;
    use crate::index::Index;
    use crate::testutil::{SfBuilder, ebcdic};
    use crate::{Decoded, decode_in};

    const BBC: [u8; 3] = [0xD3, 0xA8, 0xEB];
    const EBC: [u8; 3] = [0xD3, 0xA9, 0xEB];
    const BDD: [u8; 3] = [0xD3, 0xA6, 0xEB];
    const BDA: [u8; 3] = [0xD3, 0xEE, 0xEB];

    /// A BSD for bar code `ty` and `modifier`, 1440 units per inch.
    fn bsd(ty: u8, modifier: u8) -> Vec<u8> {
        vec![
            0x00, 0x00, 0x38, 0x40, 0x38, 0x40, 0x0B, 0x40, 0x05, 0xA0, 0x00, 0x00, ty, modifier,
            0xFF, 0xFF, 0x07, 0xFF, 0xFF, 0xFF, 0x01, 0xFF, 0xFF,
        ]
    }

    /// A BSA: HRI below, at (10, 20).
    fn bsa(special: &[u8], data: &[u8]) -> Vec<u8> {
        let mut b = vec![0x20, 0x00, 0x0A, 0x00, 0x14];
        b.extend_from_slice(special);
        b.extend_from_slice(data);
        b
    }

    /// A bar code object with `bdd` data and one BDA; decodes every record.
    fn object(bdd: &[u8], bda: &[u8]) -> Vec<Decoded> {
        let mut file = SfBuilder::new(BBC).data(&ebcdic("BAR1")).build();
        file.extend(SfBuilder::new(BDD).data(bdd).build());
        file.extend(SfBuilder::new(BDA).data(bda).build());
        file.extend(SfBuilder::new(EBC).build());
        let index = Index::build(&file);
        (0..index.records.len())
            .map(|i| {
                let d = decode_in(&file, &index.records, i, CodePage::Cp500);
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
            })
            .collect()
    }

    /// The BCOCA parts, children indented, with values.
    fn outline(d: &Decoded) -> Vec<String> {
        d.flatten()
            .into_iter()
            .skip_while(|(_, p)| !p.label.starts_with("BCOCA"))
            .skip(1)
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
    fn descriptor_with_color_triplet() {
        let mut bdd = bsd(0x01, 0x02);
        // RGB, 8 bits per component.
        bdd.extend_from_slice(&[15, 0x4E, 0, 0x01, 0, 0, 0, 0, 8, 8, 8, 0, 0x00, 0x80, 0xFF]);
        let d = &object(&bdd, &bsa(&[], b"A"))[1];
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let lines = outline(d);
        assert_eq!(lines[0], "BSD Bar Code Symbol Descriptor");
        assert!(lines.contains(&"  XUPUB 14400".to_owned()));
        assert!(lines.contains(&"  Type X'01' Code 39 (3-of-9 Code), AIM USS-39".to_owned()));
        assert!(lines.contains(&"  Color X'FF07' Device default".to_owned()));
        assert!(lines.contains(&"X'4E' Color Specification".to_owned()));
        assert!(lines.contains(&"  ColSpce X'01' RGB".to_owned()));
        assert_eq!(lines.last().unwrap(), "  Color 3 bytes");
    }

    #[test]
    fn linear_symbol_has_no_special_functions() {
        let d = &object(&bsd(0x01, 0x02), &bsa(&[], &ebcdic("AFP42")[..5]))[2];
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        assert_eq!(
            outline(d),
            [
                "BSA Bar Code Symbol Data",
                "  Bar code flags X'20' HRI below",
                "  X offset 10",
                "  Y offset 20",
                "  Data 5 bytes",
            ]
        );
    }

    #[test]
    fn qr_code_special_functions() {
        let special = [0x80, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00];
        let d = &object(&bsd(0x20, 0x02), &bsa(&special, b"HELLO"))[2];
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let lines = outline(d);
        assert_eq!(lines[4], "  QR Code Special-Function Parameters");
        assert_eq!(lines[5], "    Control flags X'80' Convert data to ASCII");
        assert_eq!(
            lines[6],
            "    Conversion X'01' Code page 500 (International #5)"
        );
        assert_eq!(
            lines[8],
            "    Error correction level X'01' Level M (15% recovery)"
        );
        assert_eq!(lines.last().unwrap(), "  Data 5 bytes");
        // QR Code with Image has more parameters: not this one.
        assert_eq!(lines.len(), 5 + 9 + 1);
    }

    #[test]
    fn aztec_counted_fields() {
        // Append ID "AB", then 1 additional parameter byte.
        let mut special = vec![0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00];
        special.extend_from_slice(&[2, 0xC1, 0xC2, 1, 0xAA]);
        let d = &object(&bsd(0x26, 0x00), &bsa(&special, b"X"))[2];
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let lines = outline(d);
        let tail: Vec<_> = lines[lines.len() - 6..].to_vec();
        assert_eq!(
            tail,
            [
                "    Total symbols 0",
                "    Append ID length 2",
                "    Append ID \"AB\"",
                "    Addl parms length 1",
                "    Addl parms 1 byte",
                "  Data 1 byte",
            ]
        );
    }

    #[test]
    fn counted_field_past_the_end() {
        let special = [0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x01];
        let d = &object(&bsd(0x1E, 0x00), &bsa(&special, &[]))[2];
        assert_eq!(kinds(d), [AnomalyKind::ShortField { name: "Macro data" }]);
    }

    #[test]
    fn modifier_selects_the_special_functions() {
        // Code 128: only modifier X'06' (Intelligent Mail Package Barcode) has some.
        let special = [0x00, 0x00, 0x00, 0x00];
        let d = &object(&bsd(0x11, 0x06), &bsa(&special, b"1"))[2];
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        assert!(outline(d).contains(&"    Banner length 0".to_owned()));
        let d = &object(&bsd(0x11, 0x02), &bsa(&special, b"1"))[2];
        assert_eq!(outline(d).last().unwrap(), "  Data 5 bytes");
    }

    #[test]
    fn bar_code_data_alone() {
        // No BDD before it: no special functions.
        let file = SfBuilder::new(BDA).data(&bsa(&[0x80], b"AB")).build();
        let index = Index::build(&file);
        let d = decode_in(&file, &index.records, 0, CodePage::Cp500);
        assert!(d.anomalies.is_empty());
        assert_eq!(outline(&d).last().unwrap(), "  Data 3 bytes");
    }

    #[test]
    fn short_descriptor() {
        let d = &object(&bsd(0x01, 0x02)[..13], &bsa(&[], b"A"))[1];
        assert_eq!(kinds(d), [AnomalyKind::ShortField { name: "Modifier" }]);
    }
}
