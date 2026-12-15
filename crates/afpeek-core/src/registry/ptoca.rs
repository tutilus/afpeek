//! PTOCA control sequences (PTOCA Reference, table 4 p. 25, syntax in ch. 4).
//!
//! Offsets count from the Control Sequence Prefix, as in the unchained syntax
//! tables: LENGTH is at 2, TYPE at 3, parameters from 4. A chained sequence has no
//! prefix and class, but keeps the same offsets. The GAR, GIR and GOR tables count
//! from LENGTH; their offsets are shifted by 2 here.

use super::syntax::{FieldDef, FieldType::*, M, O, field, reserved, rest};
use super::{Spec, SpecDoc};

/// A control sequence, both forms: the unchained function type is even, the
/// chained one odd (p. 36). Some exist in one form only.
#[derive(Debug, PartialEq, Eq)]
pub struct SequenceDef {
    /// Function type with its low-order bit cleared.
    pub function: u8,
    pub acronym: &'static str,
    pub name: &'static str,
    pub spec: Spec,
    /// Parameters, from offset 4.
    pub fields: &'static [FieldDef],
}

/// Control Sequence Introducer (p. 38): prefix and class only when unchained.
pub static INTRODUCER: &[FieldDef] = &[
    field(
        0,
        1,
        Code(&[(0x2B, "Control Sequence Prefix")]),
        "PREFIX",
        "Control Sequence Prefix",
        M,
    ),
    field(
        1,
        1,
        Code(&[(0xD3, "PTOCA")]),
        "CLASS",
        "Control sequence class",
        M,
    ),
    field(
        2,
        1,
        Ubin,
        "LENGTH",
        "Control sequence length, counting itself",
        M,
    ),
    field(3, 1, Code(&[]), "TYPE", "Control sequence function type", M),
];

/// Text in the active coded font, outside control sequences (p. 40).
pub static TEXT: FieldDef = rest(
    0,
    Char,
    "Text",
    "Graphic characters in the active coded font",
    O,
);

const fn seq(
    function: u8,
    acronym: &'static str,
    name: &'static str,
    page: u16,
    fields: &'static [FieldDef],
) -> SequenceDef {
    SequenceDef {
        function,
        acronym,
        name,
        spec: Spec {
            doc: SpecDoc::Ptoca,
            page,
        },
        fields,
    }
}

static ROTATION: &[(u32, &str)] = &[
    (0x0000, "0 degrees"),
    (0x2D00, "90 degrees"),
    (0x5A00, "180 degrees"),
    (0x8700, "270 degrees"),
];

/// Table 13, p. 103.
static STC_COLORS: &[(u32, &str)] = &[
    (0x0000, "Presentation-process default"),
    (0x0001, "Blue"),
    (0x0002, "Red"),
    (0x0003, "Pink/Magenta"),
    (0x0004, "Green"),
    (0x0005, "Turquoise/cyan"),
    (0x0006, "Yellow"),
    (0x0007, "White"),
    (0x0008, "Black"),
    (0x0009, "Dark blue"),
    (0x000A, "Orange"),
    (0x000B, "Purple"),
    (0x000C, "Dark green"),
    (0x000D, "Dark turquoise"),
    (0x000E, "Mustard"),
    (0x000F, "Gray"),
    (0x0010, "Brown"),
    (0xFF00, "Presentation-process default"),
    (0xFF01, "Blue"),
    (0xFF02, "Red"),
    (0xFF03, "Pink/Magenta"),
    (0xFF04, "Green"),
    (0xFF05, "Turquoise/cyan"),
    (0xFF06, "Yellow"),
    (0xFF07, "Presentation-process default"),
    (0xFF08, "Color of medium"),
    (0xFFFF, "Default indicator"),
];

#[rustfmt::skip]
pub(crate) static SEQUENCES: &[SequenceDef] = &[
    seq(0x6A, "UCT", "Unicode Complex Text", 122, &[
        field(4, 1, Code(&[(0x01, "Base level")]), "UCTVERS", "UCT version level", M),
        reserved(5, 1, M),
        field(6, 2, Ubin, "CTLNGTH", "Length of complex text data that follows this control sequence", M),
        field(8, 1, Bits(&[]), "CTFLGS", "Complex text processing control flags", M),
        reserved(9, 1, M),
        field(10, 1, Code(&[
            (0x02, "Enable; default paragraph direction L→R"),
            (0x04, "Enable; set paragraph direction L→R"),
            (0x05, "Enable; set paragraph direction R→L"),
            (0x12, "Enable; paragraph direction set from previous UCT; default L→R"),
            (0x20, "Disable"),
            (0x22, "Disable; text direction L→R"),
            (0x23, "Disable; text direction R→L"),
        ]), "BIDICT", "Bidi layout processing control", M),
        field(11, 1, Code(&[(0x01, "Enable"), (0x20, "Disable")]), "GLYPHCT", "Glyph processing control", M),
        reserved(12, 4, M),
        field(16, 2, Sbin, "ALTIPOS", "Alternate current inline position", M),
    ]),
    // Chained only (X'6D').
    seq(0x6C, "GLC", "Glyph Layout Control", 66, &[
        field(4, 2, Sbin, "IADVNCE", "The advance along the current baseline after processing this GLC chain", M),
        field(6, 1, Ubin, "OIDLGTH", "Length of FONTOID parameter", M),
        field(7, 1, Ubin, "FFNLGTH", "Length of FFONTNME parameter", M),
        reserved(8, 4, M),
        rest(12, Undf, "FONTOID/FFONTNME", "Object Identifier of the font, then its full name in UTF-16BE", O),
    ]),
    seq(0x72, "OVS", "Overstrike", 74, &[
        field(4, 1, Bits(&[]), "BYPSIDEN", "Bypass identifiers", M),
        field(5, 2, Code(&[]), "OVERCHAR", "Overstrike identifiers", M),
    ]),
    seq(0x74, "STC", "Set Text Color", 102, &[
        field(4, 2, Code(STC_COLORS), "FRGCOLOR", "Foreground color", M),
        field(6, 1, Reserved, "Retired", "Retired parameter (PRECSION)", O),
    ]),
    seq(0x76, "USC", "Underscore", 117, &[
        field(4, 1, Bits(&[]), "BYPSIDEN", "Bypass identifiers", M),
    ]),
    seq(0x78, "TBM", "Temporary Baseline Move", 110, &[
        field(4, 1, Code(&[]), "DIRCTION", "Direction", M),
        field(5, 1, Bits(&[]), "PRECSION", "Precision", O),
        field(6, 2, Sbin, "INCRMENT", "Temporary baseline increment", O),
    ]),
    seq(0x80, "SEC", "Set Extended Text Color", 90, &[
        reserved(4, 1, M),
        field(5, 1, Code(&[
            (0x01, "RGB"),
            (0x04, "CMYK"),
            (0x06, "Highlight color space"),
            (0x08, "CIELAB"),
            (0x40, "Standard OCA color space"),
        ]), "COLSPCE", "Color space", M),
        reserved(6, 4, M),
        field(10, 1, Ubin, "COLSIZE1", "Number of bits in component 1", M),
        field(11, 1, Ubin, "COLSIZE2", "Number of bits in component 2", M),
        field(12, 1, Ubin, "COLSIZE3", "Number of bits in component 3", M),
        field(13, 1, Ubin, "COLSIZE4", "Number of bits in component 4", M),
        rest(14, Undf, "COLVALUE", "Color specifications", M),
    ]),
    // Chained only (X'8B'); the table counts from LENGTH.
    seq(0x8A, "GIR", "Glyph ID Run", 65, &[
        reserved(4, 2, M),
        rest(6, Undf, "GLYPHID", "Glyph IDs, 2 bytes each", O),
    ]),
    seq(0x8C, "GAR", "Glyph Advance Run", 64, &[
        reserved(4, 2, M),
        rest(6, Undf, "ADVANCE", "Glyph advances along the baseline, 2 bytes each", O),
    ]),
    seq(0x8E, "GOR", "Glyph Offset Run", 71, &[
        reserved(4, 2, M),
        rest(6, Undf, "OFFSET", "Glyph offsets from the current baseline, 2 bytes each", O),
    ]),
    seq(0x98, "ENC", "Encrypted Data", 60, &[
        reserved(4, 4, M),
        rest(8, Undf, "ENCDATA", "Encrypted bytes to be decrypted", M),
    ]),
    seq(0x9A, "SKI", "Set Key Information", 100, &[
        reserved(4, 4, M),
        rest(8, Undf, "KEYINFO", "Key information", O),
    ]),
    seq(0x9C, "SEA", "Set Encrypted Alternate", 88, &[
        reserved(4, 4, M),
        rest(8, Char, "ALTTEXT", "Alternate text to be used if decryption fails", O),
    ]),
    seq(0xC0, "SIM", "Set Inline Margin", 99, &[
        field(4, 2, Sbin, "DSPLCMNT", "Displacement", M),
    ]),
    seq(0xC2, "SIA", "Set Intercharacter Adjustment", 96, &[
        field(4, 2, Sbin, "ADJSTMNT", "Adjustment", M),
        field(6, 1, Code(&[]), "DIRCTION", "Direction", O),
    ]),
    seq(0xC4, "SVI", "Set Variable Space Character Increment", 108, &[
        field(4, 2, Sbin, "INCRMENT", "Increment", M),
    ]),
    seq(0xC6, "AMI", "Absolute Move Inline", 51, &[
        field(4, 2, Sbin, "DSPLCMNT", "Displacement", M),
    ]),
    seq(0xC8, "RMI", "Relative Move Inline", 80, &[
        field(4, 2, Sbin, "INCRMENT", "Increment", M),
    ]),
    seq(0xD0, "SBI", "Set Baseline Increment", 84, &[
        field(4, 2, Sbin, "INCRMENT", "Increment", M),
    ]),
    seq(0xD2, "AMB", "Absolute Move Baseline", 49, &[
        field(4, 2, Sbin, "DSPLCMNT", "Displacement", M),
    ]),
    seq(0xD4, "RMB", "Relative Move Baseline", 78, &[
        field(4, 2, Sbin, "INCRMENT", "Increment", M),
    ]),
    seq(0xD8, "BLN", "Begin Line", 53, &[]),
    seq(0xDA, "TRN", "Transparent Data", 115, &[
        rest(4, Char, "TRNDATA", "Transparent data", O),
    ]),
    seq(0xE4, "DIR", "Draw I-axis Rule", 58, &[
        field(4, 2, Sbin, "RLENGTH", "Length", M),
        field(6, 3, Sbin, "RWIDTH", "Width", O),
    ]),
    seq(0xE6, "DBR", "Draw B-axis Rule", 56, &[
        field(4, 2, Sbin, "RLENGTH", "Length", M),
        field(6, 3, Sbin, "RWIDTH", "Width", O),
    ]),
    seq(0xEE, "RPS", "Repeat String", 82, &[
        field(4, 2, Ubin, "RLENGTH", "Repeat length", M),
        rest(6, Char, "RPTDATA", "Repeated data", O),
    ]),
    seq(0xF0, "SCFL", "Set Coded Font Local", 86, &[
        field(4, 1, Code(&[]), "LID", "Local identifier", M),
    ]),
    seq(0xF2, "BSU", "Begin Suppression", 54, &[
        field(4, 1, Code(&[]), "LID", "Suppression identifier", M),
    ]),
    seq(0xF4, "ESU", "End Suppression", 63, &[
        field(4, 1, Code(&[]), "LID", "Suppression identifier", M),
    ]),
    seq(0xF6, "STO", "Set Text Orientation", 105, &[
        field(4, 2, Code(ROTATION), "IORNTION", "I-axis orientation", M),
        field(6, 2, Code(ROTATION), "BORNTION", "B-axis orientation", M),
    ]),
    seq(0xF8, "NOP", "No Operation", 73, &[
        rest(4, Undf, "IGNDATA", "Ignored data", O),
    ]),
];

/// The control sequence of a function type, chained or not.
pub fn sequence(function: u8) -> Option<&'static SequenceDef> {
    let even = function & 0xFE;
    SEQUENCES
        .binary_search_by_key(&even, |s| s.function)
        .ok()
        .map(|i| &SEQUENCES[i])
}
