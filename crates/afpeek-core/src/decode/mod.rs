//! On-demand decoding of one record into parts, each with its byte range in the file.
//!
//! Driven by the registry's syntax tables: what they do not describe yet stays
//! `Unparsed`, and damaged lengths become anomalies, never failures. Object data
//! is decoded by a submodule per content architecture.

mod bcoca;
mod goca;
mod ioca;
mod ptoca;
mod stream;

use std::{borrow::Cow, ops::Range};

use crate::anomaly::{Anomaly, AnomalyKind};
use crate::ebcdic::{self, CodePage};
use crate::index::Record;
use crate::introducer::{SfId, SfLayout};
use crate::registry::{
    self, SfDef, SfType, TripletDef,
    syntax::{
        self, BitDef, Content, FieldDef, FieldType, GroupDef, GroupLength, Len, SequenceDef,
        TRIPLET_HEADER, Tail,
    },
};
use crate::text;

#[derive(Debug)]
pub struct Decoded {
    pub def: Option<&'static SfDef>,
    /// Contiguous and in file order; children cover parts of their parent.
    pub parts: Vec<Part>,
    /// Layout and syntax anomalies, sorted by offset.
    pub anomalies: Vec<Anomaly>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub range: Range<u64>,
    pub role: Role,
    pub label: Cow<'static, str>,
    pub value: Value,
    pub def: PartDef,
    pub children: Vec<Part>,
}

/// Where a part is described in the registry, for the info sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartDef {
    None,
    Field(&'static FieldDef),
    Triplet(&'static TripletDef),
    /// A control sequence, or an order or segment of other content architectures.
    Sequence(&'static SequenceDef),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// RDW and `0x5A`.
    Prefix,
    Introducer,
    Extension,
    Field,
    Triplet,
    Group,
    /// Self-identifying unit of object data, such as a PTOCA control sequence.
    Sequence,
    /// Characters of object data, such as PTOCA code points.
    Text,
    Padding,
    /// Not described by the registry yet, or after a damaged length.
    Unparsed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    None,
    Text(String),
    Unsigned(u64),
    Signed(i64),
    /// Shown as raw bytes.
    Bytes,
    Code {
        raw: u32,
        meaning: Option<&'static str>,
    },
    Bits {
        raw: u32,
        fields: Vec<BitValue>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitValue {
    pub def: &'static BitDef,
    pub value: u32,
    pub meaning: Option<&'static str>,
}

impl Part {
    fn new(range: Range<u64>, role: Role, label: impl Into<Cow<'static, str>>) -> Self {
        Self {
            range,
            role,
            label: label.into(),
            value: Value::None,
            def: PartDef::None,
            children: Vec::new(),
        }
    }

    fn unparsed(range: Range<u64>) -> Self {
        let mut part = Self::new(range, Role::Unparsed, "Unparsed");
        part.value = Value::Bytes;
        part
    }

    pub fn len(&self) -> u64 {
        self.range.end - self.range.start
    }

    pub fn is_empty(&self) -> bool {
        self.range.is_empty()
    }

    /// One-line value: text in quotes, numbers, codes with their meaning, set bits.
    pub fn value_text(&self) -> String {
        let hex = |raw: u32| format!("X'{raw:0w$X}'", w = 2 * self.len() as usize);
        match &self.value {
            Value::None => String::new(),
            Value::Text(s) => format!("\"{s}\""),
            Value::Unsigned(n) => n.to_string(),
            Value::Signed(n) => n.to_string(),
            Value::Bytes => match self.len() {
                1 => "1 byte".into(),
                n => format!("{n} bytes"),
            },
            Value::Code { raw, meaning } => match meaning {
                Some(m) => format!("{} {m}", hex(*raw)),
                None => hex(*raw),
            },
            Value::Bits { raw, fields } => {
                let set: Vec<_> = fields
                    .iter()
                    .filter(|b| b.value != 0)
                    .filter_map(|b| b.meaning)
                    .collect();
                if set.is_empty() {
                    hex(*raw)
                } else {
                    format!("{} {}", hex(*raw), set.join("; "))
                }
            }
        }
    }
}

impl Decoded {
    /// Parts in preorder with their depth, top-level parts at depth 0.
    pub fn flatten(&self) -> Vec<(usize, &Part)> {
        fn walk<'a>(parts: &'a [Part], depth: usize, out: &mut Vec<(usize, &'a Part)>) {
            for p in parts {
                out.push((depth, p));
                walk(&p.children, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        walk(&self.parts, 0, &mut out);
        out
    }

    /// Parts without children, in file order: together they cover the record.
    pub fn leaves(&self) -> Vec<&Part> {
        self.flatten()
            .into_iter()
            .map(|(_, p)| p)
            .filter(|p| p.children.is_empty())
            .collect()
    }
}

/// Decodes `rec` from `file` on its own, with `cp` for CHAR fields. Object data
/// continued from a previous record (IPD) is then misread: prefer [`decode_in`].
pub fn decode(file: &[u8], rec: &Record, cp: CodePage) -> Decoded {
    decode_in(file, std::slice::from_ref(rec), 0, cp)
}

/// Decodes `records[i]`, looking at its neighbours for object data split over
/// several records, such as an IOCA Image Segment over IPDs (IOCA p. 165).
pub fn decode_in(file: &[u8], records: &[Record], i: usize, cp: CodePage) -> Decoded {
    let rec = &records[i];
    let mut d = Decoder {
        file,
        cp,
        records,
        current: i,
        clip: false,
        clip_after: false,
        anomalies: Vec::new(),
    };
    let (def, parts) = if rec.is_line_data() {
        (None, d.line_data(rec))
    } else {
        (registry::sf(rec.id), d.structured_field(rec))
    };
    let mut anomalies = d.anomalies;
    anomalies.sort_by_key(|a| a.offset);
    Decoded {
        def,
        parts,
        anomalies,
    }
}

struct Decoder<'a> {
    file: &'a [u8],
    cp: CodePage,
    /// The index's records, `current` being decoded.
    records: &'a [Record],
    current: usize,
    /// The fields being laid out belong to a unit cut by the record's bounds.
    clip: bool,
    /// That unit continues after the record.
    clip_after: bool,
    anomalies: Vec<Anomaly>,
}

impl Decoder<'_> {
    fn bytes(&self, range: &Range<u64>) -> &[u8] {
        &self.file[range.start as usize..range.end as usize]
    }

    fn line_data(&mut self, rec: &Record) -> Vec<Part> {
        let file_len = self.file.len() as u64;
        let start = rec.offset.min(file_len);
        let data_start = (start + u64::from(rec.prefix)).min(file_len);
        let mut parts = vec![self.prefix(rec, start..data_start)];
        let data = data_start..rec.end().min(file_len);
        if !data.is_empty() {
            let mut line = Part::new(data.clone(), Role::Field, "Line data");
            line.value = Value::Text(ebcdic::decode_printable(self.bytes(&data), self.cp));
            parts.push(line);
        }
        parts
    }

    /// RDW (z/OS variable-length record prefix, see `envelope`) and carriage control.
    fn prefix(&mut self, rec: &Record, range: Range<u64>) -> Part {
        let mut prefix = Part::new(range.clone(), Role::Prefix, "Prefix");
        let mut pos = range.start;
        if rec.prefix >= 4 && range.end - pos >= 4 {
            let rdw = pos..pos + 4;
            let mut part = Part::new(rdw.clone(), Role::Prefix, "RDW");
            let b = self.bytes(&rdw);
            part.value = Value::Unsigned(u64::from(u16::from_be_bytes([b[0], b[1]])));
            prefix.children.push(part);
            pos = rdw.end;
        }
        if pos < range.end {
            // Line Data ch. 4, p. 40.
            let mut part = Part::new(pos..range.end, Role::Prefix, "Carriage control");
            part.value = Value::Code {
                raw: u32::from(self.file[pos as usize]),
                meaning: Some("The record is a structured field"),
            };
            prefix.children.push(part);
        }
        if prefix.children.len() == 1 {
            prefix = prefix.children.pop().unwrap();
        }
        prefix
    }

    fn structured_field(&mut self, rec: &Record) -> Vec<Part> {
        let (layout, anomalies) = SfLayout::compute(self.file, rec);
        let clamped = !anomalies.is_empty();
        self.anomalies.extend(anomalies);
        let mut parts = vec![self.prefix(rec, layout.prefix.clone())];

        let mut intro = Part::new(layout.introducer.clone(), Role::Introducer, "Introducer");
        let before = self.anomalies.len();
        self.fields(
            syntax::INTRODUCER,
            layout.introducer.start,
            layout.introducer.start,
            layout.introducer.end,
            &mut intro.children,
        );
        if clamped {
            // Already reported as a bad length.
            self.anomalies.truncate(before);
        }
        if let Some(Part {
            value: Value::Code { meaning, .. },
            ..
        }) = intro.children.get_mut(1)
        {
            *meaning = registry::sf(rec.id).map(|d| d.name);
        }
        parts.push(intro);

        if let Some(ext) = layout.extension.clone() {
            let mut part = Part::new(ext.clone(), Role::Extension, "Extension");
            self.fields(
                syntax::EXTENSION,
                ext.start,
                ext.start,
                ext.end,
                &mut part.children,
            );
            parts.push(part);
        }

        let data = layout.data.clone();
        match registry::sf_syntax(rec.id) {
            Some(s) => self.sf_data(s, data, &mut parts),
            None if !data.is_empty() => {
                let mut part = Part::unparsed(data);
                part.label = "Data".into();
                parts.push(part);
            }
            None => {}
        }

        if let Some(pad) = layout.padding {
            let mut part = Part::new(pad.clone(), Role::Padding, "Padding");
            part.value = Value::Unsigned(pad.end - pad.start);
            part.def = PartDef::Field(&syntax::PADDING);
            parts.push(part);
        }
        parts
    }

    fn sf_data(&mut self, s: &'static syntax::SfSyntax, data: Range<u64>, out: &mut Vec<Part>) {
        let first = out.len();
        let pos = self.fields(s.fields, data.start, data.start, data.end, out);
        if let (Some(content), Some(last)) = (s.content, out[first..].last_mut()) {
            let range = last.range.clone();
            last.children = match content {
                Content::Ptoca => self.ptoca(range),
                Content::Ioca => self.ioca(range),
                Content::IocaDescriptor => self.ioca_descriptor(range),
                Content::Goca => self.goca(range),
                Content::GocaDescriptor => self.goca_descriptor(range),
                Content::Bcoca => self.bcoca(range),
                Content::BcocaDescriptor => self.bcoca_descriptor(range),
            };
        }
        match s.tail {
            Tail::Triplets => self.triplets(pos, data.end, out),
            Tail::Groups(group) => {
                let fixed = &out[first..];
                let length = match group.length {
                    GroupLength::Field(offset) => Some(
                        fixed
                            .iter()
                            .find(|p| p.range.start == data.start + u64::from(offset))
                            .map_or(0, |p| match p.value {
                                Value::Unsigned(n) => n,
                                _ => 0,
                            }),
                    ),
                    _ => None,
                };
                self.groups(group, length, pos, data.end, out);
            }
            Tail::Controlled(c) => {
                let value = self.control(c.control, c.offset).unwrap_or(c.default);
                match c.format(value) {
                    Some(group) => self.groups(group, Some(u64::from(value)), pos, data.end, out),
                    None if pos < data.end => out.push(Part::unparsed(pos..data.end)),
                    None => {}
                }
            }
            Tail::Keywords(defs) => self.keywords(defs, pos, data.end, out),
            Tail::None if pos < data.end => out.push(Part::unparsed(pos..data.end)),
            Tail::None => {}
        }
    }

    /// Two-byte keywords filling `from..end`.
    fn keywords(&mut self, defs: &'static [SequenceDef], from: u64, end: u64, out: &mut Vec<Part>) {
        let mut pos = from;
        while pos < end {
            let stop = pos + 2;
            if stop > end {
                self.anomalies
                    .push(Anomaly::new(pos, AnomalyKind::BadSequence { length: 1 }));
                out.push(Part::unparsed(pos..end));
                return;
            }
            let code = u16::from(self.file[pos as usize]);
            let def = defs.iter().find(|d| d.code == code);
            let label = match def {
                Some(d) => format!("X'{code:02X}' {}", d.name),
                None => format!("Keyword X'{code:02X}'"),
            };
            let mut part = Part::new(pos..stop, Role::Sequence, label);
            match def {
                Some(d) => {
                    part.def = PartDef::Sequence(d);
                    self.fields(d.fields, pos, pos, stop, &mut part.children);
                    if let Some(Value::Code { meaning, .. }) =
                        part.children.first_mut().map(|p| &mut p.value)
                    {
                        *meaning = Some(d.name);
                    }
                }
                None => {
                    self.anomalies
                        .push(Anomaly::new(pos, AnomalyKind::UnknownSequence { code }));
                    part.children.push(Part::unparsed(pos..stop));
                }
            }
            out.push(part);
            pos = stop;
        }
    }

    /// Lays `defs` out from `base`, starting at `from`, within `..end`.
    /// Returns the position after the last field found.
    fn fields(
        &mut self,
        defs: &'static [FieldDef],
        base: u64,
        from: u64,
        end: u64,
        out: &mut Vec<Part>,
    ) -> u64 {
        let mut pos = from;
        for def in defs {
            let start = base + u64::from(def.offset);
            if self.clip && start < from {
                // Begun in a previous record: only its end is here.
                let stop = match def.len {
                    Len::Fixed(n) => start + u64::from(n),
                    Len::Rest => end,
                };
                if stop <= from {
                    continue;
                }
                let mut part = Part::new(
                    from..stop.min(end),
                    Role::Field,
                    format!("{} (continued)", def.name),
                );
                part.value = Value::Bytes;
                part.def = PartDef::Field(def);
                out.push(part);
                pos = stop.min(end);
                if stop >= end {
                    return pos;
                }
                continue;
            }
            if start >= end {
                // Trailing optional fields may be omitted (MO:DCA ch. 3, p. 30);
                // in a cut unit, the others are in the next record.
                if def.mandatory && !self.clip {
                    self.short(end, def);
                }
                break;
            }
            if start > pos {
                out.push(Part::unparsed(pos..start));
            }
            let stop = match def.len {
                Len::Fixed(n) => start + u64::from(n),
                // The rest of a unit cut by the record is in the next one too.
                Len::Rest if self.clip_after => end + 1,
                Len::Rest => end,
            };
            if stop > end && self.clip {
                let mut part =
                    Part::new(start..end, Role::Field, format!("{} (continues)", def.name));
                part.value = Value::Bytes;
                part.def = PartDef::Field(def);
                out.push(part);
                return end;
            }
            if stop > end {
                self.short(start, def);
                out.push(Part::unparsed(start..end));
                return end;
            }
            let prev = out.last().map(|p| &p.value);
            let value = self.value(def, start..stop, prev);
            out.push(Part {
                range: start..stop,
                role: Role::Field,
                label: def.name.into(),
                value,
                def: PartDef::Field(def),
                children: Vec::new(),
            });
            pos = stop;
        }
        pos
    }

    fn short(&mut self, offset: u64, def: &'static FieldDef) {
        self.anomalies.push(Anomaly::new(
            offset,
            AnomalyKind::ShortField { name: def.name },
        ));
    }

    fn value(&self, def: &FieldDef, range: Range<u64>, prev: Option<&Value>) -> Value {
        let bytes = self.bytes(&range);
        let uint = || bytes.iter().fold(0u64, |n, &b| n << 8 | u64::from(b));
        match def.ty {
            FieldType::Char => Value::Text(ebcdic::decode_printable(bytes, self.cp)),
            FieldType::Ubin if bytes.len() <= 8 => Value::Unsigned(uint()),
            FieldType::Sbin if !bytes.is_empty() && bytes.len() <= 8 => {
                let shift = 64 - 8 * bytes.len() as u32;
                Value::Signed(((uint() << shift) as i64) >> shift)
            }
            FieldType::Code(codes) if bytes.len() <= 4 => {
                let raw = uint() as u32;
                let meaning = codes.iter().find(|(c, _)| *c == raw).map(|&(_, m)| m);
                Value::Code { raw, meaning }
            }
            FieldType::Bits(bits) if bytes.len() <= 4 => {
                let raw = uint() as u32;
                let width = 8 * bytes.len() as u32;
                let fields = bits
                    .iter()
                    .map(|b| {
                        let shift = width - u32::from(b.first + b.width);
                        let value = (raw >> shift) & ((1 << b.width) - 1);
                        let meaning = b.values.iter().find(|(v, _)| *v == value).map(|&(_, m)| m);
                        BitValue {
                            def: b,
                            value,
                            meaning,
                        }
                    })
                    .collect();
                Value::Bits { raw, fields }
            }
            // FQNFmt (MO:DCA p. 371): X'10' OID, X'20' URL in US-ASCII, else CHAR.
            FieldType::Gid => match prev {
                Some(Value::Code { raw: 0x10, .. }) => Value::Bytes,
                Some(Value::Code { raw: 0x20, .. }) => {
                    Value::Text(bytes.iter().map(|&b| char::from(b)).collect())
                }
                // Full font names are in UTF-16BE (MO:DCA p. 156, 259).
                _ => Value::Text(text::decode_printable(bytes, self.cp, &mut false)),
            },
            _ => Value::Bytes,
        }
    }

    /// Triplets filling `from..end` (MO:DCA ch. 6, p. 360).
    fn triplets(&mut self, from: u64, end: u64, out: &mut Vec<Part>) {
        let mut pos = from;
        while pos < end {
            let len = self.file[pos as usize];
            let stop = pos + u64::from(len);
            if len < 3 || stop > end {
                self.anomalies
                    .push(Anomaly::new(pos, AnomalyKind::BadTriplet { length: len }));
                out.push(Part::unparsed(pos..end));
                return;
            }
            out.push(self.triplet(pos..stop));
            pos = stop;
        }
    }

    fn triplet(&mut self, range: Range<u64>) -> Part {
        let id = self.file[range.start as usize + 1];
        let byte2 = self.file[range.start as usize + 2];
        let (def, syntax) = registry::triplet_form(id, Some(byte2));
        let label = match def {
            Some(d) => format!("X'{id:02X}' {}", d.name),
            None => format!("Triplet X'{id:02X}'"),
        };
        let mut part = Part::new(range.clone(), Role::Triplet, label);
        if let Some(d) = def {
            part.def = PartDef::Triplet(d);
        }
        let children = &mut part.children;
        let mut pos = self.fields(
            TRIPLET_HEADER,
            range.start,
            range.start,
            range.end,
            children,
        );
        if let Some(Value::Code { meaning, .. }) = children.get_mut(1).map(|p| &mut p.value) {
            *meaning = def.map(|d| d.name);
        }
        if let Some(s) = syntax {
            pos = self.fields(s.fields, range.start, pos, range.end, children);
            if let Some(r) = s.repeat {
                pos = self.repeat(r, range.start, pos, range.end, children);
            }
        }
        if pos < range.end {
            children.push(Part::unparsed(pos..range.end));
        }
        part
    }

    /// Byte `offset` of the data of the nearest record `sf` before the current one,
    /// within the same object or resource: the search stops at a Begin.
    fn control(&self, sf: SfId, offset: u16) -> Option<u8> {
        for rec in self.records[..self.current].iter().rev() {
            if rec.id == sf {
                let data = SfLayout::compute(self.file, rec).0.data;
                let at = data.start + u64::from(offset);
                return (at < data.end).then(|| self.file[at as usize]);
            }
            if SfType::of(rec.id) == SfType::Begin {
                return None;
            }
        }
        None
    }

    /// Repeating groups filling `from..end` (MO:DCA ch. 3, p. 28).
    fn groups(
        &mut self,
        group: &'static GroupDef,
        fixed_len: Option<u64>,
        from: u64,
        end: u64,
        out: &mut Vec<Part>,
    ) {
        let mut pos = from;
        let mut n = 1;
        while pos < end {
            let (len, min) = match (group.length, fixed_len) {
                (GroupLength::Leading(size), _) => {
                    let size = u64::from(size);
                    let head = pos..(pos + size).min(end);
                    let len = self
                        .bytes(&head)
                        .iter()
                        .fold(0u64, |n, &b| n << 8 | u64::from(b));
                    (len, size)
                }
                (GroupLength::Field(_) | GroupLength::Control, len) => (len.unwrap_or(0), 1),
                (GroupLength::Fixed(n), _) => (u64::from(n), 1),
                (GroupLength::Counted { at, unit }, _) => {
                    let at = u64::from(at);
                    let count = (pos + at < end).then(|| self.file[(pos + at) as usize]);
                    let len = count.map_or(at + 1, |n| at + 1 + u64::from(unit) * u64::from(n));
                    (len, at + 1)
                }
            };
            let stop = pos + len;
            if len < min || stop > end {
                let length = u16::try_from(len).unwrap_or(u16::MAX);
                self.anomalies
                    .push(Anomaly::new(pos, AnomalyKind::BadGroup { length }));
                out.push(Part::unparsed(pos..end));
                return;
            }
            let mut part = Part::new(pos..stop, Role::Group, format!("Repeating group {n}"));
            let mut after = self.fields(group.fields, pos, pos, stop, &mut part.children);
            if let Some(r) = group.repeat {
                after = self.repeat(r, pos, after, stop, &mut part.children);
            }
            if group.triplets {
                self.triplets(after, stop, &mut part.children);
            } else if after < stop {
                part.children.push(Part::unparsed(after..stop));
            }
            out.push(part);
            pos = stop;
            n += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;
    use crate::testutil::{BDT, NOP, Padding, SfBuilder, ebcdic, rdw};

    const IPS: [u8; 3] = [0xD3, 0xAF, 0x5F];
    const IPO: [u8; 3] = [0xD3, 0xAF, 0xD8];
    const MCF: [u8; 3] = [0xD3, 0xAB, 0x8A];
    const MPS: [u8; 3] = [0xD3, 0xB1, 0x5F];

    /// Decodes the last record of `file`, checking that leaves cover it exactly.
    fn decode_last(file: &[u8]) -> Decoded {
        let index = Index::build(file);
        let rec = index.records.last().unwrap();
        let decoded = decode(file, rec, CodePage::Cp500);
        let leaves = decoded.leaves();
        assert_eq!(leaves.first().unwrap().range.start, rec.offset);
        assert_eq!(
            leaves.last().unwrap().range.end,
            rec.end().min(file.len() as u64)
        );
        assert!(
            leaves
                .windows(2)
                .all(|w| w[0].range.end == w[1].range.start)
        );
        for (_, p) in decoded.flatten() {
            if let (Some(first), Some(last)) = (p.children.first(), p.children.last()) {
                assert_eq!(
                    (first.range.start, last.range.end),
                    (p.range.start, p.range.end)
                );
            }
        }
        decoded
    }

    /// Top-level labels and values, for compact assertions.
    fn summary(parts: &[Part]) -> Vec<(String, String)> {
        parts
            .iter()
            .map(|p| (p.label.to_string(), p.value_text()))
            .collect()
    }

    fn fqn(kind: u8, name: &[u8]) -> Vec<u8> {
        let mut t = vec![4 + name.len() as u8, 0x02, kind, 0x00];
        t.extend_from_slice(name);
        t
    }

    fn kinds(d: &Decoded) -> Vec<AnomalyKind> {
        d.anomalies.iter().map(|a| a.kind).collect()
    }

    #[test]
    fn begin_document_with_triplet() {
        let mut data = ebcdic("DOC1").to_vec();
        data.extend_from_slice(&[0, 0]);
        data.extend(fqn(0x01, &ebcdic("REAL")));
        let file = SfBuilder::new(BDT).data(&data).build();
        let d = decode_last(&file);
        assert_eq!(d.def.unwrap().acronym, "BDT");
        assert!(d.anomalies.is_empty());
        assert_eq!(
            summary(&d.parts),
            [
                ("Carriage control", "X'5A' The record is a structured field"),
                ("Introducer", ""),
                ("DocName", "\"DOC1\""),
                ("Reserved", "2 bytes"),
                ("X'02' Fully Qualified Name", ""),
            ]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
        let triplet = &d.parts[4];
        assert_eq!(triplet.role, Role::Triplet);
        assert_eq!(triplet.range, 19..31);
        assert_eq!(
            summary(&triplet.children),
            [
                ("Tlength", "12"),
                ("Tid", "X'02' Fully Qualified Name"),
                ("FQNType", "X'01' Replace First GID name"),
                ("FQNFmt", "X'00' Character string"),
                ("FQName", "\"REAL\""),
            ]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
    }

    #[test]
    fn introducer_fields() {
        let file = SfBuilder::new(BDT).data(&ebcdic("DOC1")).build();
        let d = decode_last(&file);
        assert_eq!(d.parts[1].range, 1..9);
        assert_eq!(
            summary(&d.parts[1].children),
            [
                ("SFLength", "16"),
                ("SFTypeID", "X'D3A8A8' Begin Document"),
                ("FlagByte", "X'00'"),
                ("Reserved", "2 bytes"),
            ]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
        // DocName present, the mandatory reserved bytes are not.
        assert_eq!(kinds(&d), [AnomalyKind::ShortField { name: "Reserved" }]);
    }

    #[test]
    fn extension_and_padding() {
        let file = SfBuilder::new(NOP)
            .extension(b"X")
            .data(b"AB")
            .padding(Padding::Short(3))
            .build();
        let d = decode_last(&file);
        let roles: Vec<_> = d.parts.iter().map(|p| p.role).collect();
        assert_eq!(
            roles,
            [
                Role::Prefix,
                Role::Introducer,
                Role::Extension,
                Role::Field,
                Role::Padding
            ]
        );
        assert_eq!(
            d.parts[1].children[2].value_text(),
            "X'88' SFI extension is present; Padding data is present"
        );
        assert_eq!(d.parts[2].children[0].value, Value::Unsigned(2));
        assert_eq!(d.parts[3].label, "UndfData");
        assert_eq!(d.parts[4].value, Value::Unsigned(3));
    }

    #[test]
    fn layout_anomalies_are_kept() {
        let file = SfBuilder::new(NOP)
            .flags(crate::Introducer::FLAG_PADDING)
            .data(b"AB\x10")
            .build();
        let d = decode_last(&file);
        assert_eq!(kinds(&d), [AnomalyKind::BadPadding { length: 0x10 }]);
    }

    #[test]
    fn rdw_prefix() {
        let mut file = rdw(&SfBuilder::new(NOP).data(b"AB").build());
        file.extend(rdw(&SfBuilder::new(NOP).build()));
        let d = decode_last(&file);
        let prefix = &d.parts[0];
        assert_eq!(prefix.range, 15..20);
        assert_eq!(
            summary(&prefix.children),
            [
                ("RDW", "13"),
                ("Carriage control", "X'5A' The record is a structured field")
            ]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
    }

    #[test]
    fn line_data() {
        let mut file = rdw(&SfBuilder::new(NOP).build());
        file.extend(rdw(&ebcdic("HELLO")));
        let d = decode_last(&file);
        assert!(d.def.is_none());
        assert_eq!(
            summary(&d.parts),
            [("RDW", "12"), ("Line data", "\"HELLO\"")].map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
    }

    #[test]
    fn unknown_field_is_unparsed() {
        let file = SfBuilder::new([0xD3, 0xA7, 0x01]).data(b"ABC").build();
        let d = decode_last(&file);
        let data = d.parts.last().unwrap();
        assert_eq!(
            (data.role, &*data.label, data.range.clone()),
            (Role::Unparsed, "Data", 9..12)
        );
        assert!(d.anomalies.is_empty());
    }

    #[test]
    fn bad_triplet_length_leaves_the_rest_unparsed() {
        let mut data = ebcdic("PSEG").to_vec();
        data.extend_from_slice(&[0, 0, 1, 0, 0, 2]);
        data.extend_from_slice(&[0x04, 0x24, 0x05, 0x01, 0x40, 0x02, 0x00]);
        let file = SfBuilder::new(IPS).data(&data).build();
        let d = decode_last(&file);
        let labels: Vec<_> = d.parts[2..].iter().map(|p| (&*p.label, p.role)).collect();
        assert_eq!(
            labels,
            [
                ("PsegName", Role::Field),
                ("XpsOset", Role::Field),
                ("YpsOset", Role::Field),
                ("X'24' Resource Local ID", Role::Triplet),
                ("Unparsed", Role::Unparsed),
            ]
        );
        assert_eq!(d.parts[4].value, Value::Signed(2));
        assert_eq!(
            d.anomalies,
            [Anomaly::new(27, AnomalyKind::BadTriplet { length: 0x40 })]
        );
    }

    #[test]
    fn negative_offsets() {
        let mut data = ebcdic("PSEG").to_vec();
        data.extend_from_slice(&[0xFF, 0xFF, 0xFE, 0x00, 0x00, 0x10]);
        let file = SfBuilder::new(IPS).data(&data).build();
        let d = decode_last(&file);
        assert_eq!(d.parts[3].value, Value::Signed(-2));
        assert_eq!(d.parts[4].value, Value::Signed(16));
    }

    #[test]
    fn field_cut_short() {
        let mut data = ebcdic("PSEG").to_vec();
        data.extend_from_slice(&[0, 0]);
        let file = SfBuilder::new(IPS).data(&data).build();
        let d = decode_last(&file);
        assert_eq!(
            d.anomalies,
            [Anomaly::new(
                17,
                AnomalyKind::ShortField { name: "XpsOset" }
            )]
        );
        assert_eq!(d.parts.last().unwrap().role, Role::Unparsed);
    }

    #[test]
    fn trailing_optional_field_may_be_omitted() {
        let mut data = ebcdic("OVL").to_vec();
        data.extend_from_slice(&[0; 6]);
        let file = SfBuilder::new(IPO).data(&data).build();
        let d = decode_last(&file);
        assert!(d.anomalies.is_empty());
        assert_eq!(d.parts.last().unwrap().label, "YolOset");
    }

    #[test]
    fn unknown_triplet_keeps_its_header() {
        let file = SfBuilder::new(IPO)
            .data(&[&ebcdic("OVL")[..], &[0; 8], &[0x04, 0xF0, 1, 2]].concat())
            .build();
        let d = decode_last(&file);
        let t = d.parts.last().unwrap();
        assert_eq!(t.label, "Triplet X'F0'");
        assert_eq!(t.def, PartDef::None);
        assert_eq!(
            summary(&t.children),
            [("Tlength", "4"), ("Tid", "X'F0'"), ("Unparsed", "2 bytes")]
                .map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
    }

    #[test]
    fn repeating_groups_of_triplets() {
        let mut data = vec![0x00, 0x0A, 0x04, 0x24, 0x05, 0x01, 0x04, 0x26, 0x2D, 0x00];
        data.extend_from_slice(&[0x00, 0x06, 0x04, 0x24, 0x05, 0x02]);
        data.extend_from_slice(&[0x00, 0x30, 0xAA]);
        let file = SfBuilder::new(MCF).data(&data).build();
        let d = decode_last(&file);
        let groups: Vec<_> = d.parts[2..]
            .iter()
            .map(|p| (&*p.label, p.children.len()))
            .collect();
        assert_eq!(
            groups,
            [
                ("Repeating group 1", 3),
                ("Repeating group 2", 2),
                ("Unparsed", 0)
            ]
        );
        assert_eq!(
            d.parts[2].children[2].children[2].value_text(),
            "X'2D00' 90 degrees"
        );
        assert_eq!(
            d.anomalies,
            [Anomaly::new(25, AnomalyKind::BadGroup { length: 0x30 })]
        );
    }

    #[test]
    fn keywords_known_unknown_and_cut() {
        const MMC: [u8; 3] = [0xD3, 0xA7, 0x88];
        let data = [1, 0xFF, 0xF4, 0x03, 0x33, 0x01, 0xFC];
        let file = SfBuilder::new(MMC).data(&data).build();
        let d = decode_last(&file);
        let labels: Vec<_> = d.parts[2..].iter().map(|p| p.label.as_ref()).collect();
        assert_eq!(
            labels,
            [
                "MMCid",
                "Constant",
                "X'F4' Duplex control",
                "Keyword X'33'",
                "Unparsed"
            ]
        );
        assert_eq!(
            summary(&d.parts[4].children),
            [
                ("Keyword".to_owned(), "X'F4' Duplex control".to_owned()),
                ("Value".to_owned(), "X'03' Tumble duplex".to_owned()),
            ]
        );
        assert_eq!(
            kinds(&d),
            [
                AnomalyKind::UnknownSequence { code: 0x33 },
                AnomalyKind::BadSequence { length: 1 }
            ]
        );
    }

    #[test]
    fn triplets_with_repeated_fields() {
        // PMC, then mixing rules and a finishing operation with two positions.
        const PMC: [u8; 3] = [0xD3, 0xA7, 0xAF];
        let data = [
            &[1, 0][..],
            &[6, 0x71, 0x70, 1, 0x73, 0xFF],
            &[13, 0x85, 3, 0, 0, 3, 2, 0, 5, 0, 70, 0, 220],
        ]
        .concat();
        let d = decode_last(&SfBuilder::new(PMC).data(&data).build());
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let values = |i: usize, label: &str| -> Vec<String> {
            let parts = d.parts[i].children.iter().flat_map(|p| &p.children);
            let parts = parts.filter(|p| p.label == label);
            parts.map(Part::value_text).collect()
        };
        assert_eq!(
            values(4, "Value"),
            ["X'01' Overpaint", "X'FF' MO:DCA default mixing rule"]
        );
        assert_eq!(values(5, "OpPos"), ["70", "220"]);
    }

    #[test]
    fn short_medium_descriptor_is_tolerated() {
        // Old MDDs end after YmUnits (MO:DCA p. 257).
        const MDD: [u8; 3] = [0xD3, 0xA6, 0x88];
        let d = decode_last(
            &SfBuilder::new(MDD)
                .data(&[0, 0, 0x38, 0x40, 0x38, 0x40])
                .build(),
        );
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
    }

    #[test]
    fn repeating_groups_sized_by_a_field() {
        let mut data = vec![0x0C, 0, 0, 0];
        for name in ["S1", "S2"] {
            data.extend_from_slice(&[0; 4]);
            data.extend_from_slice(&ebcdic(name));
        }
        let file = SfBuilder::new(MPS).data(&data).build();
        let d = decode_last(&file);
        assert!(d.anomalies.is_empty());
        let names: Vec<_> = d.parts[4..]
            .iter()
            .map(|g| g.children[1].value_text())
            .collect();
        assert_eq!(names, ["\"S1\"", "\"S2\""]);
    }

    #[test]
    fn zero_group_length_is_reported() {
        let file = SfBuilder::new(MPS).data(&[0, 0, 0, 0, 1, 2]).build();
        let d = decode_last(&file);
        assert_eq!(
            d.anomalies,
            [Anomaly::new(13, AnomalyKind::BadGroup { length: 0 })]
        );
    }

    #[test]
    fn bits_and_url() {
        // Object Classification on a BOC: StrucFlgs X'FC00'.
        let mut t = vec![0x18, 0x10, 0x00, 0x01, 0x00, 0x00, 0xFC, 0x00];
        t.extend_from_slice(&[0; 16]);
        let url = b"http://a";
        let mut data = ebcdic("OBJ").to_vec();
        data.extend(t);
        data.extend_from_slice(&[4 + url.len() as u8, 0x02, 0xCE, 0x20]);
        data.extend_from_slice(url);
        let file = SfBuilder::new([0xD3, 0xA8, 0x92]).data(&data).build();
        let d = decode_last(&file);
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let flags = &d.parts[3].children[5];
        let Value::Bits { raw, fields } = &flags.value else {
            panic!("{flags:?}")
        };
        assert_eq!(*raw, 0xFC00);
        assert!(fields.iter().all(|b| b.value == 0b11));
        assert_eq!(
            fields[2].meaning,
            Some("Object data is carried in OCD structured fields")
        );
        assert_eq!(d.parts[4].children[4].value, Value::Text("http://a".into()));
    }

    const BCP: [u8; 3] = [0xD3, 0xA8, 0x87];
    const CPC: [u8; 3] = [0xD3, 0xA7, 0x87];
    const CPI: [u8; 3] = [0xD3, 0x8C, 0x87];
    const BFN: [u8; 3] = [0xD3, 0xA8, 0x89];
    const FNC: [u8; 3] = [0xD3, 0xA7, 0x89];
    const FNI: [u8; 3] = [0xD3, 0x8C, 0x89];

    /// A CPC with CPI groups of format `cpirglen`.
    fn cpc(cpirglen: u8) -> Vec<u8> {
        let mut d = ebcdic("SP010000").to_vec();
        d.extend_from_slice(&[0x00, cpirglen, 0x40, 0x40, 0x00]);
        SfBuilder::new(CPC).data(&d).build()
    }

    /// Decodes the last record of `file` with its neighbours.
    fn decode_last_in(file: &[u8]) -> Decoded {
        let index = Index::build(file);
        let last = index.records.len() - 1;
        let d = decode_in(file, &index.records, last, CodePage::Cp500);
        let leaves = d.leaves();
        assert!(
            leaves
                .windows(2)
                .all(|w| w[0].range.end == w[1].range.start)
        );
        assert_eq!(leaves.last().unwrap().range.end, index.records[last].end());
        d
    }

    fn group_values(d: &Decoded) -> Vec<Vec<String>> {
        d.parts
            .iter()
            .filter(|p| p.role == Role::Group)
            .map(|g| {
                g.children
                    .iter()
                    .map(|c| format!("{}={}", c.label, c.value_text()))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn groups_follow_their_control_field() {
        // Double-byte code points: CPC byte 9 is X'0B'.
        let mut cpi = ebcdic("LA020000").to_vec();
        cpi.extend_from_slice(&[0x00, 0x42, 0xC1]);
        let mut file = SfBuilder::new(BCP).data(&ebcdic("T1SAMPLE")).build();
        file.extend(cpc(0x0B));
        file.extend(SfBuilder::new(CPI).data(&cpi).build());
        let d = decode_last_in(&file);
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        assert_eq!(
            group_values(&d),
            [["GCGID=\"LA020000\"", "PrtFlags=X'00'", "CodePoint=17089"]]
        );
        // Without a CPC, the default single-byte format: 10 bytes.
        let file = SfBuilder::new(CPI).data(&cpi[..10]).build();
        let d = decode_last_in(&file);
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        assert_eq!(group_values(&d)[0][2], "CodePoint=66");
    }

    #[test]
    fn counted_groups_with_unicode_values() {
        // X'FE': single-byte code point, a count, then 4-byte Unicode values.
        let mut cpi = ebcdic("LA020000").to_vec();
        cpi.extend_from_slice(&[0x00, 0xC1, 2, 0, 0, 0, 0x41, 0, 0, 0x03, 0x01]);
        cpi.extend(ebcdic("SP010000"));
        cpi.extend_from_slice(&[0x00, 0x40, 0]);
        let mut file = cpc(0xFE);
        file.extend(SfBuilder::new(CPI).data(&cpi).build());
        let d = decode_last_in(&file);
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let groups: Vec<_> = d.parts.iter().filter(|p| p.role == Role::Group).collect();
        assert_eq!(groups.len(), 2);
        let first: Vec<_> = groups[0]
            .children
            .iter()
            .map(|c| c.label.to_string())
            .collect();
        assert_eq!(
            first,
            [
                "GCGID",
                "PrtFlags",
                "CodePoint",
                "Count",
                "Unicode scalar value 1",
                "Unicode scalar value 2"
            ]
        );
        assert_eq!(
            groups[0].children[5].children[0].value,
            Value::Unsigned(0x301)
        );
        assert_eq!(groups[1].children.len(), 4);
    }

    #[test]
    fn short_groups_omit_optional_fields() {
        // An outline font: FNI groups of 10 bytes (FNC byte 15).
        let mut fnc = vec![0x01, 0x1F, 0x00, 0x00, 0x02, 0x02, 0x03, 0xE8, 0x03, 0xE8];
        fnc.extend_from_slice(&[0, 0, 0, 0, 0x1A, 0x0A, 0x00, 0, 0, 0, 0x16, 0x00]);
        let mut fni = ebcdic("LA020000").to_vec();
        fni.extend_from_slice(&[0x02, 0x9A]);
        let mut file = SfBuilder::new(BFN).data(&ebcdic("CZSAMPLE")).build();
        file.extend(SfBuilder::new(FNC).data(&fnc).build());
        file.extend(SfBuilder::new(FNI).data(&fni).build());
        let d = decode_last_in(&file);
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        assert_eq!(group_values(&d), [["GCGID=\"LA020000\"", "CharInc=666"]]);
    }

    #[test]
    fn triplet_form_follows_its_qualifier() {
        // BCP with a Font Resource Management triplet (X'63' Type 2).
        let mut data = ebcdic("T1SAMPLE").to_vec();
        data.extend_from_slice(&[21, 0x63, 0x02, 0, 0, 0, 1]);
        data.extend_from_slice(&[0xF2, 0xF6, 0xF3, 0xF4, 0xF9, 0xF1, 0xF2, 0xF3, 0xF0]);
        data.extend_from_slice(&[0xF0, 0xF0, 0xF0, 0xF0, 0xF0]);
        let d = decode_last_in(&SfBuilder::new(BCP).data(&data).build());
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let t = d.parts.last().unwrap();
        assert_eq!(t.label, "X'63' Font Resource Management");
        assert_eq!(t.children[3].label, "RMValue");
        assert_eq!(t.children[3].value, Value::Unsigned(1));
    }
}
