//! Keywords of the Medium Modification Control (MO:DCA p. 289), two bytes each:
//! the keyword and its parameter.

use super::syntax::{FieldDef, FieldType, FieldType::*, M, SequenceDef, field};
use super::{Spec, SpecDoc};

pub const KEYWORD: FieldDef = field(0, 1, Code(&[]), "Keyword", "Medium modification keyword", M);

const fn value(ty: FieldType, meaning: &'static str) -> FieldDef {
    field(1, 1, ty, "Value", meaning, M)
}

const fn keyword(
    code: u16,
    page: u16,
    name: &'static str,
    fields: &'static [FieldDef],
) -> SequenceDef {
    SequenceDef {
        code,
        acronym: "",
        name,
        spec: Spec {
            doc: SpecDoc::Modca,
            page,
        },
        fields,
        repeat: None,
    }
}

#[rustfmt::skip]
pub(super) static MMC_KEYWORDS: &[SequenceDef] = &[
    keyword(0x0E, 289, "Horizontal print adjustment", &[KEYWORD, value(Code(&[]), "Horizontal print adjustment; retired for the IBM 3800 printer")]),
    keyword(0x90, 289, "Media destination selector, high", &[KEYWORD, value(Ubin, "High-order portion of the media destination ID")]),
    keyword(0x91, 289, "Media destination selector, low", &[KEYWORD, value(Ubin, "Low-order portion of the media destination ID")]),
    keyword(0xA0, 289, "Fixed medium information", &[KEYWORD, value(Code(&[(0xFF, "All currently supported identifiers")]), "Local identifier of the fixed medium information to apply")]),
    keyword(0xA1, 289, "Fixed perforation cut", &[KEYWORD, value(Code(&[(0x00, "Apply")]), "Apply a perforation cut at a fixed location on the physical medium")]),
    keyword(0xA2, 289, "Fixed separation cut", &[KEYWORD, value(Code(&[(0x00, "Apply")]), "Apply a separation cut at a fixed location on the physical medium")]),
    keyword(0xB4, 289, "Presentation subsystem set-up ID, high", &[KEYWORD, value(Code(&[]), "Presentation subsystem set-up ID: high-order byte")]),
    keyword(0xB5, 289, "Presentation subsystem set-up ID, low", &[KEYWORD, value(Code(&[]), "Presentation subsystem set-up ID: low-order byte")]),
    keyword(0xD1, 289, "Offset stack/edge mark change", &[KEYWORD, value(Code(&[
        (0x00, "No offset stack or edge mark change"),
        (0x01, "Apply offset stack or edge mark change"),
    ]), "Offset stack/edge mark change")]),
    keyword(0xD2, 289, "Medium Preprinted Form Overlay", &[KEYWORD, value(Ubin, "Medium Preprinted Form Overlay (M-PFO) local ID")]),
    keyword(0xE0, 289, "Media source selection format", &[KEYWORD, value(Code(&[
        (0x01, "Media source selector in Format 1"),
        (0x02, "Media source selector in Format 2"),
    ]), "Format of the X'E1' keyword")]),
    // Its values depend on X'E0': left without names.
    keyword(0xE1, 290, "Media source selector", &[KEYWORD, value(Code(&[]), "Format 1: media source ID (X'01'–X'04'), X'41' envelope, X'64' manual feed; Format 2: X'01'–X'FF'")]),
    keyword(0xE8, 290, "Media type local ID, high", &[KEYWORD, value(Ubin, "Media type local ID: high-order byte")]),
    keyword(0xE9, 290, "Media type local ID, low", &[KEYWORD, value(Ubin, "Media type local ID: low-order byte")]),
    keyword(0xF1, 290, "Forms flash", &[KEYWORD, value(Code(&[]), "Forms flash; retired for the IBM 3800 printer")]),
    keyword(0xF2, 290, "Medium overlay", &[KEYWORD, value(Ubin, "Medium overlay local identifier")]),
    keyword(0xF3, 290, "Text suppression", &[KEYWORD, value(Ubin, "Text suppression local identifier")]),
    keyword(0xF4, 290, "Duplex control", &[KEYWORD, value(Code(&[
        (0x01, "Simplex"),
        (0x02, "Normal duplex"),
        (0x03, "Tumble duplex"),
    ]), "Duplex control")]),
    keyword(0xF8, 290, "Print quality control", &[KEYWORD, value(Code(&[
        (0x01, "Lowest quality level"),
        (0xFE, "Highest quality level"),
        (0xFF, "Printer default"),
    ]), "Print quality level")]),
    keyword(0xF9, 290, "Constant forms control", &[KEYWORD, value(Code(&[
        (0x00, "Inactive"),
        (0x01, "Active"),
    ]), "Constant forms control")]),
    keyword(0xFC, 290, "N-up format control", &[KEYWORD, value(Code(&[
        (0x01, "1-up format"),
        (0x02, "2-up format"),
        (0x03, "3-up format"),
        (0x04, "4-up format"),
    ]), "N-up format control")]),
];
