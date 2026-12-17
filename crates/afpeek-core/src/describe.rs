//! One line saying what a record holds, for lists: text, names, values.

use std::ops::Range;

use crate::decode::{Decoded, Part, Role, Value, decode_in};
use crate::ebcdic::{self, CodePage};
use crate::index::Record;
use crate::introducer::{SfId, SfLayout};
use crate::registry::{self, syntax::Content};
use crate::text;

const TLE: SfId = SfId([0xD3, 0xA0, 0x90]);
const PGD: SfId = SfId([0xD3, 0xA6, 0xAF]);
const NOP: SfId = SfId([0xD3, 0xEE, 0xEE]);

/// Beyond this, only text is read: lists describe records at each redraw.
const MAX_DECODED: u64 = 8 << 10;

/// What `records[i]` holds, in about `max` characters: the text of a PTX, a NOP
/// or a line, the name and value of a TLE, the size of a page, the names in other
/// fields. `None` when there is nothing short to say (images, fonts…).
pub fn describe(
    file: &[u8],
    records: &[Record],
    i: usize,
    cp: CodePage,
    max: usize,
) -> Option<String> {
    let rec = records.get(i)?;
    let line = if rec.is_line_data() {
        let len = file.len() as u64;
        let start = rec.offset + u64::from(rec.prefix);
        plain_text(file, start.min(len)..rec.end().min(len), cp, max)?
    } else {
        let data = SfLayout::compute(file, rec).0.data;
        match registry::sf_syntax(rec.id)?.content {
            Some(Content::Ptoca) => text::preview(file, data, cp, max),
            Some(_) => return None,
            None if rec.id == NOP => plain_text(file, data, cp, max)?,
            None if data.end - data.start > MAX_DECODED => return None,
            None => {
                let decoded = decode_in(file, records, i, cp);
                match rec.id {
                    TLE => tag(&decoded),
                    PGD => page_size(&decoded)?,
                    _ => names(&decoded),
                }
            }
        }
    };
    let line = line.trim();
    (!line.is_empty()).then(|| match line.char_indices().nth(max) {
        Some((end, _)) => line[..end].to_owned(),
        None => line.to_owned(),
    })
}

/// Data with no defined encoding, if it reads as text: ASCII, else EBCDIC.
fn plain_text(file: &[u8], range: Range<u64>, cp: CodePage, max: usize) -> Option<String> {
    let bytes = &file[range.start as usize..range.end as usize];
    let bytes = &bytes[..bytes.len().min(max)];
    let ascii = bytes
        .iter()
        .all(|b| b.is_ascii_graphic() || b" \t\r\n".contains(b))
        && bytes.iter().any(u8::is_ascii_alphanumeric);
    let text = if ascii {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        ebcdic::decode(bytes, cp)
    };
    let controls = text.chars().filter(|c| c.is_control()).count();
    (controls * 4 <= bytes.len()).then(|| text.chars().map(text::printable).collect())
}

/// All parts with this label, in file order.
fn labeled<'a>(decoded: &'a Decoded, label: &str) -> Vec<&'a Part> {
    let mut parts = decoded.leaves();
    parts.retain(|p| p.label == label);
    parts
}

fn number(decoded: &Decoded, label: &str) -> Option<i64> {
    match labeled(decoded, label).first()?.value {
        Value::Unsigned(n) => i64::try_from(n).ok(),
        Value::Signed(n) => Some(n),
        Value::Code { raw, .. } => Some(i64::from(raw)),
        _ => None,
    }
}

/// `name = value` of a Tag Logical Element (MO:DCA p. 356).
fn tag(decoded: &Decoded) -> String {
    let text = |label| {
        let parts = labeled(decoded, label);
        let texts = parts.iter().filter_map(|p| match &p.value {
            Value::Text(t) => Some(t.as_str()),
            _ => None,
        });
        texts.collect::<Vec<_>>().join(", ")
    };
    format!("{} = {}", text("FQName"), text("AttVal"))
}

/// Page size in millimeters (MO:DCA p. 323).
fn page_size(decoded: &Decoded) -> Option<String> {
    let side = |base, units, size| {
        // Units are counted over 10 inches or 10 centimeters.
        let base = match number(decoded, base)? {
            0 => 254.0,
            1 => 100.0,
            _ => return None,
        };
        let units = number(decoded, units).filter(|&n| n > 0)?;
        Some(number(decoded, size)? as f64 * base / units as f64)
    };
    let x = side("XpgBase", "XpgUnits", "XpgSize")?;
    let y = side("YpgBase", "YpgUnits", "YpgSize")?;
    Some(format!("{x:.0} × {y:.0} mm"))
}

/// Names and other text of the fields, by repeating group after its local ID
/// (the one PTOCA's SCFL selects a font by), then the position, if any.
fn names(decoded: &Decoded) -> String {
    fn walk<'a>(parts: &'a [Part], out: &mut Vec<&'a str>, id: &mut Option<u32>) {
        for p in parts {
            match &p.value {
                Value::Text(t)
                    if t.chars().any(char::is_alphanumeric) && !out.contains(&t.as_str()) =>
                {
                    out.push(t);
                }
                Value::Code { raw, .. } if p.label == "ResLID" => *id = Some(*raw),
                _ => {}
            }
            walk(&p.children, out, id);
        }
    }
    let mut items = Vec::new();
    let (groups, fields): (Vec<_>, Vec<_>) =
        decoded.parts.iter().partition(|p| p.role == Role::Group);
    let mut own = Vec::new();
    for p in fields {
        walk(std::slice::from_ref(p), &mut own, &mut None);
    }
    if !own.is_empty() {
        items.push(own.join(" "));
    }
    for group in groups {
        let (mut texts, mut id) = (Vec::new(), None);
        walk(&group.children, &mut texts, &mut id);
        match id {
            _ if texts.is_empty() => {}
            Some(id) => items.push(format!("{id}: {}", texts.join(" "))),
            None => items.push(texts.join(" ")),
        }
    }
    let mut line = items.join(", ");
    // Includes: IPS (p. 237), IPO (p. 235), IOB (p. 214).
    for (x, y) in [
        ("XpsOset", "YpsOset"),
        ("XolOset", "YolOset"),
        ("XoaOset", "YoaOset"),
    ] {
        if let (Some(x), Some(y)) = (number(decoded, x), number(decoded, y)) {
            line.push_str(&format!(" at {x}, {y}"));
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;
    use crate::testutil::{BPG, SfBuilder, ebcdic as name, rdw};
    use crate::{Envelope, envelope};

    fn one(sf: Vec<u8>) -> Option<String> {
        let index = Index::build(&sf);
        describe(&sf, &index.records, 0, CodePage::Cp500, 40)
    }

    #[test]
    fn sample_records() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/data/samples/sample.afp"
        );
        let file = std::fs::read(path).unwrap();
        let index = Index::build(&file);
        let all = |acronym: &str| -> Vec<Option<String>> {
            let id = registry::sf_by_acronym(acronym).unwrap().id;
            let records = index.records.iter().enumerate();
            records
                .filter(|(_, r)| r.id == id)
                .map(|(i, _)| describe(&file, &index.records, i, CodePage::Cp500, 60))
                .collect()
        };
        let first = |acronym| all(acronym).remove(0).unwrap_or_default();
        assert_eq!(first("BPG"), "PGN00001");
        assert_eq!(first("EPG"), "PGN00001");
        assert_eq!(first("IMM"), "M1LETTER");
        assert_eq!(first("TLE"), "CustomerId = 0001");
        assert_eq!(first("PGD"), "210 × 297 mm");
        assert_eq!(first("IPO"), "O1SAMPLE at 0, 0");
        assert!(first("MCF").starts_with("2: C0N20000 T1V10500, 4: C0H20000 T1V10500"));
        assert!(all("IPD").iter().all(Option::is_none));
        let ptx = all("PTX");
        assert_eq!(ptx[0].as_deref(), Some("afpeek sample · Letter"));
        assert_eq!(
            ptx[1].as_deref(),
            Some("Jane Doe | 12 Example Street | 75000 Paris | Subject: Your a")
        );
        // Each letter placed apart, in UTF-16BE.
        assert!(
            ptx[5]
                .as_ref()
                .unwrap()
                .starts_with("Embedded TrueType font: DejaVu Sans — àéîõü € | ")
        );
        assert_eq!(first("NOP"), "afpeek sample generated by Apache FOP",);
        assert_eq!(first("MDR"), "DejaVuSans TrueType/OpenType Font Resource");
    }

    #[test]
    fn nop_in_either_encoding_or_binary() {
        let nop = |data: &[u8]| one(SfBuilder::new(crate::testutil::NOP).data(data).build());
        assert_eq!(nop(b"made by x 1.0").as_deref(), Some("made by x 1.0"));
        assert_eq!(nop(&name("HELLO")).as_deref(), Some("HELLO"));
        assert_eq!(nop(&[0, 1, 2, 3, 0xC1]), None);
        assert_eq!(nop(&[]), None);
    }

    #[test]
    fn line_data_and_unnamed_records() {
        let mut file = rdw(&name("LINE 1"));
        file.extend(rdw(&SfBuilder::new(BPG).build()));
        let index = Index::build_with(&file, Envelope::Rdw);
        let line = |i| describe(&file, &index.records, i, CodePage::Cp500, 4);
        assert_eq!(line(0).as_deref(), Some("LINE"));
        assert_eq!(line(1), None);
        assert_eq!(line(2), None);
    }

    /// Cut anywhere, or lengths changed: never a panic.
    #[test]
    fn damaged_files() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/data/samples/sample-damaged.afp"
        );
        let file = std::fs::read(path).unwrap();
        let index = Index::build_with(&file, envelope::detect(&file));
        for cut in [0, 1, 7, 33] {
            let file = &file[..file.len() - cut];
            for i in 0..index.records.len() {
                describe(file, &index.records, i, CodePage::Cp500, 50);
            }
        }
    }
}
