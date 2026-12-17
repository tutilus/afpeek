//! One line saying what a record holds, for lists: text, names, values.

use std::ops::Range;

use crate::decode::{Decoded, Part, PartDef, Role, Value, decode_in};
use crate::ebcdic::{self, CodePage};
use crate::index::Record;
use crate::introducer::{SfId, SfLayout};
use crate::registry::{self, syntax::Content};
use crate::text;

const TLE: SfId = SfId([0xD3, 0xA0, 0x90]);
const PGD: SfId = SfId([0xD3, 0xA6, 0xAF]);
const MDD: SfId = SfId([0xD3, 0xA6, 0x88]);
const MCC: SfId = SfId([0xD3, 0xA2, 0x88]);
const MFC: SfId = SfId([0xD3, 0xA0, 0x88]);
const MMC: SfId = SfId([0xD3, 0xA7, 0x88]);
const PGP: SfId = SfId([0xD3, 0xB1, 0xAF]);
const IEL: SfId = SfId([0xD3, 0xB2, 0xA7]);
const LLE: SfId = SfId([0xD3, 0xB4, 0x90]);
const IID: SfId = SfId([0xD3, 0xA6, 0x7B]);
const NOP: SfId = SfId([0xD3, 0xEE, 0xEE]);

/// Beyond this, only text is read: lists describe records at each redraw.
const MAX_DECODED: u64 = 8 << 10;

/// What `records[i]` holds, in about `max` characters: the text of a PTX, a NOP
/// or a line, the name and value of a TLE, the size of a page or medium, the settings of
/// a medium map, the target of an index element or a link, the names in other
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
                    PGD => size(&decoded, "pg")?,
                    MDD => medium(&decoded)?,
                    MCC => copies(&decoded),
                    MFC => finishing(&decoded),
                    MMC => modifications(&decoded),
                    PGP => placements(&decoded),
                    IEL => index_element(&decoded),
                    LLE => link(&decoded),
                    IID => points(&decoded)?,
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

/// Size in millimeters of a page (`what` is "pg", MO:DCA p. 323) or of a medium
/// ("m", p. 257).
fn size(decoded: &Decoded, what: &str) -> Option<String> {
    let side = |axis: char| {
        let field = |name| number(decoded, &format!("{axis}{what}{name}"));
        // Units are counted over 10 inches or 10 centimeters.
        let base = match field("Base")? {
            0 => 254.0,
            1 => 100.0,
            _ => return None,
        };
        let units = field("Units").filter(|&n| n > 0)?;
        Some(field("Size")? as f64 * base / units as f64)
    };
    let (x, y) = (side('X')?, side('Y')?);
    Some(format!("{x:.0} × {y:.0} mm"))
}

/// Medium size, if one is given (MO:DCA p. 258), and orientation.
fn medium(decoded: &Decoded) -> Option<String> {
    let sides = [number(decoded, "XmSize")?, number(decoded, "YmSize")?];
    // The size loaded in the printer, or a default.
    let size = match sides.iter().any(|n| [0, 0xFF_FFFF].contains(n)) {
        true => "size not specified".to_owned(),
        false => size(decoded, "m")?,
    };
    let orientation = meanings(decoded, "MedOrient").into_iter().next();
    Some(orientation.map_or(size.clone(), |o| format!("{size}, {o}")))
}

/// Documented meanings of the codes with this label.
fn meanings(decoded: &Decoded, label: &str) -> Vec<&'static str> {
    labeled(decoded, label)
        .iter()
        .filter_map(|p| match p.value {
            Value::Code { meaning, .. } => meaning,
            _ => None,
        })
        .collect()
}

/// Numbers with these labels in each repeating group, 0 if missing.
fn groups<const N: usize>(decoded: &Decoded, labels: [&str; N]) -> Vec<[i64; N]> {
    let number = |group: &Part, label: &str| {
        let part = group.children.iter().find(|p| p.label == label);
        match part.map(|p| &p.value) {
            Some(&Value::Unsigned(n)) => n as i64,
            Some(&Value::Signed(n)) => n,
            Some(&Value::Code { raw, .. }) => i64::from(raw),
            _ => 0,
        }
    };
    let groups = decoded.parts.iter().filter(|p| p.role == Role::Group);
    groups.map(|g| labels.map(|l| number(g, l))).collect()
}

/// Copy numbers and the MMC applied to them (MO:DCA p. 246).
fn copies(decoded: &Decoded) -> String {
    let groups = groups(decoded, ["Startnum", "Stopnum", "MMCid"]);
    let lines = groups.iter().map(|[start, stop, mmc]| {
        let copies = match start == stop {
            true => format!("copy {start}"),
            false => format!("copies {start}–{stop}"),
        };
        format!("{copies}: MMC {mmc}")
    });
    lines.collect::<Vec<_>>().join(", ")
}

/// Scope and operations (MO:DCA p. 279).
fn finishing(decoded: &Decoded) -> String {
    let scope = meanings(decoded, "MFCScpe").join("");
    let operations = meanings(decoded, "FOpType").join(", ");
    match operations.is_empty() {
        true => scope,
        false => format!("{operations} ({scope})"),
    }
}

/// `id: keyword value, …` (MO:DCA p. 289).
fn modifications(decoded: &Decoded) -> String {
    let keywords = decoded.parts.iter().filter_map(|p| match p.def {
        // X'E0' only tells how to read X'E1'.
        PartDef::Sequence(def) if def.code != 0xE0 => Some((def, p.children.get(1)?)),
        _ => None,
    });
    let keywords = keywords.map(|(def, value)| match &value.value {
        Value::Code {
            meaning: Some(m), ..
        } => (*m).to_owned(),
        _ => format!("{} {}", def.name, value.value_text()),
    });
    let id = number(decoded, "MMCid").unwrap_or(0);
    format!("{id}: {}", keywords.collect::<Vec<_>>().join(", "))
}

/// Side, partition, position and rotation of each page (MO:DCA p. 326).
fn placements(decoded: &Decoded) -> String {
    let groups = groups(decoded, ["SHside", "XmOset", "YmOset", "PGorient"]);
    let lines = groups.iter().map(|[side, x, y, rotation]| {
        let mut line = match side >> 4 {
            0 => String::new(),
            partition => format!("partition {partition} "),
        };
        line.push_str(if side & 1 == 0 { "front" } else { "back" });
        line.push_str(&format!(" at {x}, {y}"));
        // Nine bits of degrees, then minutes.
        if *rotation != 0 {
            line.push_str(&format!(" rotated {}°", rotation >> 7));
        }
        line
    });
    lines.collect::<Vec<_>>().join(", ")
}

/// Adds the text values of `parts` to `out`, once each, and finds their local ID.
fn walk<'a>(parts: &'a [Part], out: &mut Vec<&'a str>, id: &mut Option<u32>) {
    for p in parts {
        match &p.value {
            Value::Text(t)
                if t.chars().any(char::is_alphanumeric) && !out.contains(&t.as_str()) =>
            {
                out.push(t);
            }
            Value::Code { raw, .. } if p.label == "ResLID" => *id = Some(*raw),
            // MMO (p. 301), MSU (p. 311), MCF-1 (p. 625).
            Value::Unsigned(n) if ["OVLid", "SUPid", "CFLid"].contains(&&*p.label) => {
                *id = u32::try_from(*n).ok();
            }
            _ => {}
        }
        walk(&p.children, out, id);
    }
}

/// Names, then where the indexed object is, in bytes from the Begin Document
/// (MO:DCA p. 210, 396).
fn index_element(decoded: &Decoded) -> String {
    let high = number(decoded, "DirByHi");
    let offset = match number(decoded, "DirByOff") {
        Some(0xFFFF_FFFF) if high.is_none() => " outside the document".to_owned(),
        Some(low) => format!(" at byte {:X}", high.unwrap_or(0) << 32 | low),
        None => String::new(),
    };
    names(decoded) + &offset
}

/// Type, source and target (MO:DCA p. 239).
fn link(decoded: &Decoded) -> String {
    let end = |function: u32| {
        let mut texts = Vec::new();
        for group in decoded.parts.iter().filter(|p| p.role == Role::Group) {
            let is = |p: &Part| {
                p.label == "RGFunct"
                    && matches!(p.value, Value::Code { raw, .. } if raw == function)
            };
            if group.children.iter().any(is) {
                walk(&group.children, &mut texts, &mut None);
            }
        }
        match texts.is_empty() {
            true => "…".to_owned(),
            false => texts.join(" "),
        }
    };
    let kind = meanings(decoded, "LnkType").join("");
    format!("{kind}: {} → {}", end(2), end(3))
}

/// Size of an IM image (MO:DCA p. 631).
fn points(decoded: &Decoded) -> Option<String> {
    let (x, y) = (number(decoded, "XSize")?, number(decoded, "YSize")?);
    Some(format!("{x} × {y} points"))
}

/// Names and other text of the fields, by repeating group after its local ID
/// (the one PTOCA's SCFL selects a font by), then the position, if any.
fn names(decoded: &Decoded) -> String {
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
        // LND, RCD, XMD (Line Data p. 98, 124, 151).
        ("IPos", "BPos"),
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
    fn form_map_records() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/data/samples/sample-formmap.afp"
        );
        let file = std::fs::read(path).unwrap();
        let index = Index::build(&file);
        let all = |acronym: &str| -> Vec<String> {
            let id = registry::sf_by_acronym(acronym).unwrap().id;
            let records = index.records.iter().enumerate();
            records
                .filter(|(_, r)| r.id == id)
                .map(|(i, _)| describe(&file, &index.records, i, CodePage::Cp500, 200).unwrap())
                .collect()
        };
        assert_eq!(all("BMM"), ["M1LETTER", "M1INVOIC"]);
        assert_eq!(
            all("MDD"),
            [
                "210 × 297 mm",
                "210 × 297 mm, Portrait",
                "size not specified, Landscape"
            ]
        );
        assert_eq!(
            all("MCC"),
            ["copy 1: MMC 1, copy 1: MMC 2", "copies 1–2: MMC 1"]
        );
        assert_eq!(
            all("MMC")[0],
            "1: Media source selector X'01', \
             Media type local ID, high 0, Media type local ID, low 1, Medium overlay 1, \
             Normal duplex"
        );
        assert_eq!(all("MMC")[2], "1: Simplex, 2-up format");
        assert_eq!(
            all("MFC"),
            [
                "Corner staple (Document level MFC, all documents)",
                "Edge stitch (Medium map level MFC, collection of media or sheets)"
            ]
        );
        assert_eq!(
            all("PGP"),
            [
                "front at 0, 0",
                "front at 0, 0, back at 0, 0",
                "partition 1 front at 0, 0 rotated 90°, partition 2 front at 8419, -100 rotated 90°"
            ]
        );
        assert_eq!(all("MMO"), ["1: O1SAMPLE"]);
        assert_eq!(all("MSU"), ["1: SECRET"]);
        assert_eq!(all("MMT"), ["1: PLAIN"]);
        assert_eq!(all("MMD"), ["2: STACKER"]);
        assert_eq!(all("PMC"), ["O1SAMPLE"]);
        assert_eq!(all("MCF-1"), ["1: X0SAMPLE, 2: T1V10500 C0H20000"]);
        // Fields missing: nothing invented.
        assert_eq!(one(SfBuilder::new(MDD.0).build()), None);
        assert_eq!(one(SfBuilder::new(PGP.0).data(&[1]).build()), None);
    }

    #[test]
    fn index_and_links() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/data/samples/sample-index.afp"
        );
        let file = std::fs::read(path).unwrap();
        let index = Index::build(&file);
        let all = |acronym: &str| -> Vec<Option<String>> {
            let id = registry::sf_by_acronym(acronym).unwrap().id;
            let records = index.records.iter().enumerate();
            records
                .filter(|(_, r)| r.id == id)
                .map(|(i, _)| describe(&file, &index.records, i, CodePage::Cp500, 200))
                .collect()
        };
        let one_of = |acronym: &str| all(acronym)[0].clone().unwrap();
        assert!(one_of("IEL").starts_with("IDX00001 PGP00001 M1LETTER at byte "));
        assert_eq!(
            one_of("LLE"),
            "Navigation link: DOC00001 PGN00001 → DOC00001 PGN00003"
        );
        assert_eq!(one_of("IID"), "16 × 16 points");
        assert_eq!(one_of("IOC"), "at 300, 2700");
        assert_eq!(one_of("PPO"), "O1SAMPLE");
        assert_eq!(one_of("IPG"), "PGN00009 DOC00002");
        assert_eq!(all("IRD"), [None]);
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
