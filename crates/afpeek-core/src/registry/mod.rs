//! Data-driven registry of structured fields and triplets: names, and the syntax
//! of those described so far.
//!
//! Static tables built from the AFPC references (see `docs/references.md`):
//! MO:DCA tables 53 and 55, FOCA tables 22 and 23, Line Data appendix B,
//! type and category codes from MO:DCA ch. 3; syntax from MO:DCA ch. 5 and 6.
//! Object data units (PTOCA, IOCA, GOCA) are in their own modules.

pub mod bcoca;
mod foca;
pub mod goca;
pub mod ioca;
mod linedata;
mod mmc;
pub mod ptoca;
mod sf_syntax;
mod sf_table;
mod structure;
pub mod syntax;
mod triplet_syntax;
mod triplet_table;

use std::borrow::Cow;

use crate::introducer::SfId;

use foca::FOCA_SYNTAX;
use linedata::LINE_DATA_SYNTAX;
use sf_syntax::SF_SYNTAX;
use sf_table::SF_DEFS;
use syntax::{SfSyntax, TripletSyntax};
use triplet_syntax::TRIPLET_SYNTAX;
use triplet_table::TRIPLET_DEFS;

/// AFPC reference document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpecDoc {
    Modca,
    Foca,
    LineData,
    Ptoca,
    Ioca,
    Goca,
    Bcoca,
}

impl SpecDoc {
    pub fn title(self) -> &'static str {
        match self {
            SpecDoc::Modca => "MO:DCA Reference",
            SpecDoc::Foca => "FOCA Reference",
            SpecDoc::LineData => "AFP Programming Guide and Line Data Reference",
            SpecDoc::Ptoca => "PTOCA Reference",
            SpecDoc::Ioca => "IOCA Reference",
            SpecDoc::Goca => "GOCA for AFP Reference",
            SpecDoc::Bcoca => "BCOCA Reference",
        }
    }
}

/// Where a definition lives: document and printed page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Spec {
    pub doc: SpecDoc,
    pub page: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Current,
    /// "(C)": kept for compatibility with earlier formats.
    Coexistence,
    /// "(O)": should no longer be generated.
    Obsolete,
    /// "(R)": removed from the architecture.
    Retired,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SfDef {
    pub id: SfId,
    pub acronym: &'static str,
    pub name: &'static str,
    pub status: Status,
    pub spec: Spec,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TripletDef {
    pub id: u8,
    pub name: &'static str,
    pub status: Status,
    pub spec: Spec,
}

pub fn sf(id: SfId) -> Option<&'static SfDef> {
    SF_DEFS
        .binary_search_by_key(&id, |d| d.id)
        .ok()
        .map(|i| &SF_DEFS[i])
}

/// Case-insensitive.
pub fn sf_by_acronym(acronym: &str) -> Option<&'static SfDef> {
    SF_DEFS
        .iter()
        .find(|d| d.acronym.eq_ignore_ascii_case(acronym))
}

/// All known structured fields, sorted by ID.
pub fn sfs() -> &'static [SfDef] {
    SF_DEFS
}

/// Structured fields `input` may be the beginning of, case ignored: those whose
/// acronym or hex ID starts with it, then those whose name contains it.
pub fn complete_sf(input: &str) -> Vec<&'static SfDef> {
    let input = input.trim().to_uppercase();
    let hex: String = input.split_whitespace().collect();
    let starts = |d: &SfDef| {
        d.acronym.to_uppercase().starts_with(&input) || d.id.to_string().starts_with(&hex)
    };
    let (mut found, others): (Vec<_>, Vec<_>) = SF_DEFS.iter().partition(|d| starts(d));
    found.sort_by_key(|d| d.acronym);
    let named = others.into_iter();
    found.extend(named.filter(|d| d.name.to_uppercase().contains(&input)));
    found
}

/// Triplets a structured field takes: those it must have, then the others, each with
/// the type of name for an FQN (X'02'), 0 for others. `None` if not known.
#[allow(clippy::type_complexity)]
pub fn triplets_of(id: SfId) -> Option<(Vec<(u8, u8)>, Vec<(u8, u8)>)> {
    let i = structure::TRIPLETS
        .binary_search_by_key(&id, |t| t.id)
        .ok()?;
    let split = |uses: &[u16]| uses.iter().map(|u| u.to_be_bytes().into()).collect();
    let t = &structure::TRIPLETS[i];
    Some((split(t.required), split(t.optional)))
}

/// Structured fields the element begun by `id` holds, NOP aside. `None` if not known.
pub fn contents_of(id: SfId) -> Option<&'static [SfId]> {
    let i = structure::CONTENTS
        .binary_search_by_key(&id, |c| c.id)
        .ok()?;
    Some(structure::CONTENTS[i].holds)
}

/// First current definition; see [`triplet_variants`] for all of them.
pub fn triplet(id: u8) -> Option<&'static TripletDef> {
    triplet_variants(id).first()
}

/// All definitions of an ID, current first. The right one depends on context (e.g. fonts).
pub fn triplet_variants(id: u8) -> &'static [TripletDef] {
    let start = TRIPLET_DEFS.partition_point(|d| d.id < id);
    let end = TRIPLET_DEFS.partition_point(|d| d.id <= id);
    &TRIPLET_DEFS[start..end]
}

/// All known triplets, sorted by ID.
pub fn triplets() -> &'static [TripletDef] {
    TRIPLET_DEFS
}

/// Syntax of a structured field, if described yet.
pub fn sf_syntax(id: SfId) -> Option<&'static SfSyntax> {
    [SF_SYNTAX, FOCA_SYNTAX, LINE_DATA_SYNTAX]
        .into_iter()
        .find_map(|table| {
            table
                .binary_search_by_key(&id, |s| s.id)
                .ok()
                .map(|i| &table[i])
        })
}

/// Syntax of the first form of a triplet, if described yet; see [`triplet_form`].
pub fn triplet_syntax(id: u8) -> Option<&'static TripletSyntax> {
    let i = TRIPLET_SYNTAX.partition_point(|s| s.id < id);
    TRIPLET_SYNTAX.get(i).filter(|s| s.id == id)
}

/// Definition and syntax of a triplet, from its ID and its byte 2 when the ID has
/// several forms (FOCA X'63' Type 1 and Type 2).
pub fn triplet_form(
    id: u8,
    byte2: Option<u8>,
) -> (Option<&'static TripletDef>, Option<&'static TripletSyntax>) {
    let start = TRIPLET_SYNTAX.partition_point(|s| s.id < id);
    let end = TRIPLET_SYNTAX.partition_point(|s| s.id <= id);
    let syntax = TRIPLET_SYNTAX[start..end]
        .iter()
        .find(|s| s.qualifier.is_none() || s.qualifier == byte2);
    let def = match syntax {
        Some(s) => triplet_variants(id).get(usize::from(s.variant)),
        None => triplet(id),
    };
    (def, syntax)
}

/// Function from the ID's type code (MO:DCA ch. 3, table 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SfType {
    Attribute,
    CopyCount,
    Descriptor,
    Control,
    Begin,
    End,
    Map,
    Position,
    Process,
    Include,
    Migration,
    Variable,
    Link,
    Data,
    /// Not defined by MO:DCA (FOCA and line data use others).
    Other(u8),
}

static TYPE_CODES: &[(u8, SfType, &str)] = &[
    (0xA0, SfType::Attribute, "Attribute"),
    (0xA2, SfType::CopyCount, "Copy Count"),
    (0xA6, SfType::Descriptor, "Descriptor"),
    (0xA7, SfType::Control, "Control"),
    (SfType::BEGIN_CODE, SfType::Begin, "Begin"),
    (SfType::END_CODE, SfType::End, "End"),
    (0xAB, SfType::Map, "Map"),
    (0xAC, SfType::Position, "Position"),
    (0xAD, SfType::Process, "Process"),
    (0xAF, SfType::Include, "Include"),
    (0xB1, SfType::Migration, "Migration"),
    (0xB2, SfType::Variable, "Variable"),
    (0xB4, SfType::Link, "Link"),
    (0xEE, SfType::Data, "Data"),
];

impl SfType {
    /// Type codes tested on every record by the indexing pass.
    pub const BEGIN_CODE: u8 = 0xA8;
    pub const END_CODE: u8 = 0xA9;

    pub fn of(id: SfId) -> Self {
        Self::from_code(id.type_code())
    }

    pub fn from_code(code: u8) -> Self {
        TYPE_CODES
            .iter()
            .find(|(c, _, _)| *c == code)
            .map_or(SfType::Other(code), |&(_, t, _)| t)
    }

    pub fn name(self) -> Option<&'static str> {
        TYPE_CODES
            .iter()
            .find(|(_, t, _)| *t == self)
            .map(|&(_, _, n)| n)
    }
}

/// Component from the ID's category code, shared by a Begin and its End (MO:DCA ch. 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SfCategory(pub u8);

static CATEGORY_CODES: &[(u8, &str)] = &[
    (0x5F, "Page Segment"),
    (0x6B, "Object Area"),
    (0x7B, "IM Image"),
    (0x88, "Medium"),
    (0x8A, "Coded Font"),
    (0x90, "Process Element"),
    (0x92, "Object Container"),
    (0x9B, "Presentation Text"),
    (0xA5, "Print File"),
    (0xA7, "Index"),
    (0xA8, "Document"),
    (0xAD, "Page Group"),
    (0xAF, "Page"),
    (0xBB, "Graphics"),
    (0xC3, "Data Resource"),
    (0xC4, "Document Environment Group"),
    (0xC6, "Resource Group"),
    (0xC7, "Object Environment Group"),
    (0xC9, "Active Environment Group"),
    (0xCC, "Medium Map"),
    (0xCD, "Form Map"),
    (0xCE, "Name Resource"),
    (0xD8, "Page Overlay"),
    (0xD9, "Resource Environment Group"),
    (0xDC, "Preprinted Form Overlay"),
    (0xDF, "Overlay"),
    (0xEA, "Data Suppression"),
    (0xEB, "Bar Code"),
    (0xEE, "No Operation"),
    (0xFB, "Image"),
];

impl SfCategory {
    pub fn of(id: SfId) -> Self {
        SfCategory(id.category_code())
    }

    pub fn name(self) -> Option<&'static str> {
        CATEGORY_CODES
            .iter()
            .find(|(c, _)| *c == self.0)
            .map(|&(_, n)| n)
    }
}

/// Registry name, or `type / category` for unknown IDs (e.g. `Begin / X'01'`).
pub fn display_name(id: SfId) -> Cow<'static, str> {
    if id == SfId::LINE_DATA {
        return Cow::Borrowed("Line Record");
    }
    if let Some(def) = sf(id) {
        return Cow::Borrowed(def.name);
    }
    let ty = SfType::of(id)
        .name()
        .map_or_else(|| format!("X'{:02X}'", id.type_code()), str::to_owned);
    let cat = SfCategory::of(id)
        .name()
        .map_or_else(|| format!("X'{:02X}'", id.category_code()), str::to_owned);
    Cow::Owned(format!("{ty} / {cat}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BPG: SfId = SfId([0xD3, 0xA8, 0xAF]);

    #[test]
    fn structure_names_known_fields_and_triplets() {
        let triplets = structure::TRIPLETS;
        assert!(triplets.windows(2).all(|w| w[0].id < w[1].id));
        for t in triplets {
            let syntax = sf_syntax(t.id).unwrap();
            let takes = match syntax.tail {
                syntax::Tail::Triplets => true,
                syntax::Tail::Groups(g) => g.triplets,
                _ => false,
            };
            assert!(takes, "{}", t.id);
            for used in t.required.iter().chain(t.optional) {
                let [triplet, name] = used.to_be_bytes();
                assert!(triplet_syntax(triplet).is_some(), "{} {triplet:02X}", t.id);
                assert_eq!(triplet == 0x02, name != 0, "{}", t.id);
            }
        }
        let contents = structure::CONTENTS;
        assert!(contents.windows(2).all(|w| w[0].id < w[1].id));
        for c in contents {
            assert_eq!(SfType::of(c.id), SfType::Begin);
            assert!(c.holds.iter().all(|&id| sf(id).is_some()), "{}", c.id);
        }
        let (required, _) = triplets_of(sf_by_acronym("MPO").unwrap().id).unwrap();
        assert_eq!(required, [(0x02, 0x84), (0x24, 0)]);
        assert!(contents_of(sf_by_acronym("TLE").unwrap().id).is_none());
    }

    #[test]
    fn completes_acronyms_ids_and_names() {
        let found = |input| -> Vec<_> { complete_sf(input).iter().map(|d| d.acronym).collect() };
        assert_eq!(found("bp"), ["BPF", "BPG", "BPM", "BPS", "BPT"]);
        assert_eq!(found("D3 A8 AF"), ["BPG"]);
        assert_eq!(found("begin page")[..1], ["BPS"]);
        assert!(found("begin page").contains(&"BPG"));
        assert!(found("xyz").is_empty());
        assert_eq!(found("").len(), sfs().len());
    }

    #[test]
    fn sf_table_is_strictly_sorted() {
        assert!(SF_DEFS.windows(2).all(|w| w[0].id < w[1].id));
    }

    #[test]
    fn sf_table_has_all_sources() {
        let count = |doc| SF_DEFS.iter().filter(|d| d.spec.doc == doc).count();
        assert_eq!(count(SpecDoc::Modca), 98, "MO:DCA table 53");
        assert_eq!(count(SpecDoc::Foca), 19, "FOCA table 22, minus NOP");
        assert_eq!(
            count(SpecDoc::LineData),
            15,
            "Line Data appendix B, minus MO:DCA"
        );
    }

    #[test]
    fn sf_ids_are_in_modca_class() {
        assert!(SF_DEFS.iter().all(|d| d.id.class_code() == 0xD3));
    }

    #[test]
    fn sf_acronyms_are_unique() {
        let mut acronyms: Vec<_> = SF_DEFS.iter().map(|d| d.acronym).collect();
        acronyms.sort_unstable();
        let total = acronyms.len();
        acronyms.dedup();
        assert_eq!(acronyms.len(), total);
    }

    #[test]
    fn begin_and_end_pairs_share_category() {
        for begin in SF_DEFS.iter().filter(|d| SfType::of(d.id) == SfType::Begin) {
            let end = SfId([0xD3, 0xA9, begin.id.category_code()]);
            assert!(sf(end).is_some(), "no End for {}", begin.acronym);
        }
    }

    #[test]
    fn modca_type_codes_are_known() {
        for d in SF_DEFS.iter().filter(|d| d.spec.doc == SpecDoc::Modca) {
            assert!(
                !matches!(SfType::of(d.id), SfType::Other(_)),
                "unknown type for {}",
                d.acronym
            );
        }
    }

    #[test]
    fn lookup_by_id() {
        let bpg = sf(BPG).unwrap();
        assert_eq!(bpg.acronym, "BPG");
        assert_eq!(bpg.name, "Begin Page");
        assert_eq!(bpg.status, Status::Current);
        assert_eq!(
            bpg.spec,
            Spec {
                doc: SpecDoc::Modca,
                page: 164
            }
        );

        let bfn = sf(SfId([0xD3, 0xA8, 0x89])).unwrap();
        assert_eq!((bfn.acronym, bfn.spec.doc), ("BFN", SpecDoc::Foca));

        let lnd = sf(SfId([0xD3, 0xA6, 0xE7])).unwrap();
        assert_eq!((lnd.acronym, lnd.spec.doc), ("LND", SpecDoc::LineData));

        assert!(sf(SfId([0xD3, 0x00, 0x00])).is_none());
    }

    #[test]
    fn status_is_parsed_from_name_suffix() {
        let ptd1 = sf_by_acronym("PTD-1").unwrap();
        assert_eq!(ptd1.name, "Presentation Text Descriptor Format-1");
        assert_eq!(ptd1.status, Status::Coexistence);
        assert_eq!(sf_by_acronym("CTC").unwrap().status, Status::Obsolete);
    }

    #[test]
    fn lookup_by_acronym_ignores_case() {
        assert_eq!(sf_by_acronym("bpg").unwrap().id, BPG);
        assert!(sf_by_acronym("XYZ").is_none());
    }

    #[test]
    fn triplet_table_is_sorted_current_first() {
        assert!(TRIPLET_DEFS.windows(2).all(|w| {
            let retired = |d: &TripletDef| d.status == Status::Retired;
            (w[0].id, retired(&w[0])) <= (w[1].id, retired(&w[1]))
        }));
    }

    #[test]
    fn triplet_lookup_prefers_current_definition() {
        assert_eq!(triplet(0x02).unwrap().name, "Fully Qualified Name");
        assert_eq!(triplet(0x10).unwrap().name, "Object Classification");
        assert_eq!(triplet_variants(0x10).len(), 2);
        assert_eq!(triplet_variants(0x10)[1].status, Status::Retired);
        // X'63': retired in MO:DCA, current in FOCA.
        assert_eq!(triplet(0x63).unwrap().spec.doc, SpecDoc::Foca);
        assert!(triplet(0x03).is_none());
        assert!(triplet_variants(0x03).is_empty());
    }

    /// Fixed fields in order, without overlap; areas running to the end come last.
    fn check_fields(what: &str, fields: &[syntax::FieldDef], start: u16) {
        let mut pos = start;
        for (i, f) in fields.iter().enumerate() {
            assert!(f.offset >= pos, "{what}: {} overlaps", f.name);
            match f.len {
                syntax::Len::Fixed(n) => pos = f.offset + n,
                syntax::Len::Rest => assert_eq!(i, fields.len() - 1, "{what}: {}", f.name),
            }
            if let syntax::FieldType::Bits(bits) = f.ty {
                let width = match f.len {
                    syntax::Len::Fixed(n) => n * 8,
                    syntax::Len::Rest => 0,
                };
                assert!(
                    bits.iter().all(|b| u16::from(b.first + b.width) <= width),
                    "{what}: {}",
                    f.name
                );
            }
        }
    }

    #[test]
    fn sf_syntax_is_sorted_and_registered() {
        for table in [SF_SYNTAX, FOCA_SYNTAX, LINE_DATA_SYNTAX] {
            assert!(table.windows(2).all(|w| w[0].id < w[1].id));
        }
        // Every registered field is described, once.
        for d in sfs() {
            let tables = [SF_SYNTAX, FOCA_SYNTAX, LINE_DATA_SYNTAX];
            let count = tables
                .iter()
                .flat_map(|t| t.iter())
                .filter(|s| s.id == d.id)
                .count();
            assert_eq!(count, 1, "{} {}", d.id, d.acronym);
        }
        assert_eq!(FOCA_SYNTAX.len(), 19, "FOCA ch. 6, without NOP");
        for s in SF_SYNTAX.iter().chain(FOCA_SYNTAX).chain(LINE_DATA_SYNTAX) {
            let def = sf(s.id).unwrap_or_else(|| panic!("{} not registered", s.id));
            check_fields(def.acronym, s.fields, 0);
            match s.tail {
                syntax::Tail::Groups(g) => check_fields(def.acronym, g.fields, 0),
                syntax::Tail::Controlled(c) => {
                    for (_, g) in c.formats {
                        check_fields(def.acronym, g.fields, 0);
                    }
                    assert!(c.format(c.default).is_some(), "{}", def.acronym);
                    assert!(sf(c.control).is_some());
                }
                syntax::Tail::Keywords(k) => {
                    assert!(k.windows(2).all(|w| w[0].code < w[1].code));
                    for d in k {
                        check_fields(d.name, d.fields, 0);
                        assert_eq!(d.fields.len(), 2, "{}", d.name);
                    }
                }
                _ => {}
            }
        }
    }

    #[test]
    fn triplet_syntax_is_sorted_and_registered() {
        // Sorted by ID, then qualifier; several forms only with qualifiers.
        assert!(TRIPLET_SYNTAX.windows(2).all(|w| {
            (w[0].id, w[0].qualifier) < (w[1].id, w[1].qualifier)
                && (w[0].id < w[1].id || w[0].qualifier.is_some())
        }));
        for s in TRIPLET_SYNTAX {
            let def = triplet_variants(s.id)
                .get(usize::from(s.variant))
                .unwrap_or_else(|| panic!("X'{:02X}' not registered", s.id));
            check_fields(def.name, s.fields, 2);
            if let Some(r) = s.repeat {
                check_fields(def.name, r.fields, 0);
            }
        }
    }

    #[test]
    fn triplet_forms() {
        let name = |id, byte2| triplet_form(id, byte2).0.map(|d| d.name);
        assert_eq!(name(0x63, Some(0x01)), Some("CRC Resource Management"));
        assert_eq!(name(0x63, Some(0x02)), Some("Font Resource Management"));
        // An unknown form keeps the first definition, without syntax.
        assert_eq!(name(0x63, Some(0x07)), Some("CRC Resource Management"));
        assert!(triplet_form(0x63, Some(0x07)).1.is_none());
        assert_eq!(
            triplet_form(0x02, None).1.unwrap().fields[0].name,
            "FQNType"
        );
    }

    #[test]
    fn ptoca_sequences_are_sorted_and_even() {
        let seqs = ptoca::SEQUENCES;
        assert!(seqs.windows(2).all(|w| w[0].code < w[1].code));
        assert!(seqs.iter().all(|s| s.code & 1 == 0 && s.code <= 0xFF));
        assert_eq!(seqs.len(), 31, "PTOCA table 4");
        for s in seqs {
            check_fields(s.acronym, s.fields, 4);
        }
        assert_eq!(ptoca::sequence(0xDB).unwrap().acronym, "TRN");
        assert_eq!(ptoca::sequence(0x6D).unwrap().acronym, "GLC");
        assert!(ptoca::sequence(0x00).is_none());
    }

    #[test]
    fn ioca_fields_are_sorted() {
        let sdfs = ioca::SDFS;
        assert!(sdfs.windows(2).all(|w| w[0].code < w[1].code));
        assert_eq!(sdfs.len(), 27, "IOCA table 3");
        for s in sdfs {
            let header = if s.code > 0xFF { 4 } else { 2 };
            assert!(s.code <= 0xFF || s.code >> 8 == u16::from(ioca::EXTENDED));
            check_fields(s.name, s.fields, header);
        }
        check_fields("IDD", ioca::IDD, 0);
        assert_eq!(ioca::sdf_def(0xFE92).unwrap().name, "Image Data");
        assert!(ioca::sdf_def(0x99).is_none());
    }

    #[test]
    fn goca_orders_are_sorted_and_fit_their_format() {
        use goca::Format;
        let orders = goca::ORDERS;
        assert!(orders.windows(2).all(|w| w[0].code < w[1].code));
        assert_eq!(orders.len(), 61, "GOCA table 20");
        for o in orders {
            let format = match o.code {
                c if c > 0xFF => {
                    assert_eq!(c >> 8, u16::from(goca::EXTENDED), "{}", o.acronym);
                    Format::Extended
                }
                c => Format::of(c as u8),
            };
            let start = match format {
                Format::Fixed1 => 1,
                Format::Fixed2 => {
                    // One operand byte (p. 78).
                    assert!(o.fields.iter().all(|f| f.offset == 1), "{}", o.acronym);
                    1
                }
                Format::Long => 2,
                Format::Extended => 4,
            };
            check_fields(o.acronym, o.fields, start);
            if let Some(r) = o.repeat {
                let after = o.fields.last().map_or(start, |f| match f.len {
                    syntax::Len::Fixed(n) => f.offset + n,
                    syntax::Len::Rest => u16::MAX,
                });
                assert!(r.offset >= after, "{}", o.acronym);
                check_fields(o.acronym, r.fields, 0);
                let size = r.fields.last().map(|f| f.offset + 1).unwrap_or(0);
                assert!(size <= r.size, "{}", o.acronym);
            }
        }
        assert_eq!(goca::order_def(0xC1).unwrap().acronym, "GLINE");
        assert_eq!(goca::order_def(0xFEDD).unwrap().acronym, "GRGD");
        assert!(goca::order_def(0xC9).is_none());
        check_fields("BSI", goca::BEGIN_SEGMENT.fields, 2);
        let params = goca::GDD_PARAMETERS;
        assert!(params.windows(2).all(|w| w[0].code < w[1].code));
        for p in params {
            check_fields(p.name, p.fields, 2);
        }
    }

    #[test]
    fn bcoca_structures_fit() {
        check_fields("BSD", bcoca::BSD.fields, 0);
        assert_eq!(
            bcoca::BSD.fields.last().unwrap().offset,
            21,
            "23 bytes, p. 31"
        );
        check_fields("BSA", bcoca::BSA.fields, 0);
        let specials = bcoca::SPECIAL_FUNCTIONS;
        assert_eq!(specials.len(), 8, "p. 99");
        for s in specials {
            check_fields(s.def.name, s.def.fields, 5);
            for c in s.counted {
                assert_eq!(c.length.offset, 0, "{}", s.def.name);
                assert_eq!(
                    c.length.len,
                    syntax::Len::Fixed(c.data.offset),
                    "{}",
                    s.def.name
                );
                assert_eq!(c.data.len, syntax::Len::Rest, "{}", s.def.name);
            }
        }
        assert!(triplet_syntax(0x4E).is_some());
        let qr = |m| bcoca::special_functions(0x20, m).map(|s| s.def.spec.page);
        assert_eq!((qr(0x02), qr(0x12), qr(0x00)), (Some(131), Some(139), None));
        assert!(bcoca::special_functions(0x1C, 0x01).is_some());
        assert!(bcoca::special_functions(0x01, 0x01).is_none());
    }

    #[test]
    fn goca_order_formats() {
        use goca::Format;
        assert_eq!(Format::of(0x00), Format::Fixed1);
        assert_eq!(Format::of(0x68), Format::Fixed2);
        assert_eq!(Format::of(0x0A), Format::Fixed2);
        assert_eq!(Format::of(0x71), Format::Fixed2);
        assert_eq!(Format::of(0x60), Format::Long);
        assert_eq!(Format::of(0x11), Format::Long);
        assert_eq!(Format::of(0xC1), Format::Long);
        assert_eq!(Format::of(0xFE), Format::Extended);
    }

    #[test]
    fn syntax_lookup() {
        let bdt = sf_syntax(SfId([0xD3, 0xA8, 0xA8])).unwrap();
        assert_eq!(bdt.fields[0].name, "DocName");
        assert_eq!(bdt.tail, syntax::Tail::Triplets);
        assert!(sf_syntax(SfId([0xD3, 0xA7, 0x01])).is_none());
        assert_eq!(triplet_syntax(0x02).unwrap().fields[2].name, "FQName");
        assert!(triplet_syntax(0x03).is_none());
    }

    #[test]
    fn type_and_category() {
        assert_eq!(SfType::of(BPG), SfType::Begin);
        assert_eq!(SfType::Begin.name(), Some("Begin"));
        assert_eq!(SfCategory::of(BPG).name(), Some("Page"));
        assert_eq!(SfType::from_code(0x8C), SfType::Other(0x8C));
        assert_eq!(SfType::Other(0x8C).name(), None);
        assert_eq!(SfCategory(0x00).name(), None);
    }

    #[test]
    fn display_name_falls_back_on_type_and_category() {
        assert_eq!(display_name(BPG), "Begin Page");
        assert_eq!(display_name(SfId::LINE_DATA), "Line Record");
        assert_eq!(display_name(SfId([0xD3, 0xA8, 0x01])), "Begin / X'01'");
        assert_eq!(display_name(SfId([0xD3, 0x01, 0xAF])), "X'01' / Page");
    }
}
