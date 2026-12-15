// Syntax of the AFP font structured fields, transcribed from FOCA 6 ch. 6 at the
// pages given (FOCA, appendix A for the list). Their IDs are registered in
// MO:DCA; their syntax is only in FOCA. Sorted by ID (checked by a test).
//
// Several fields hold repeating groups whose length is given by a control field
// of an earlier structured field of the same resource: CFC for CFI, CPC for CPI,
// FNC for FNI, FNM, FNO and FNP.

use super::syntax::{
    BitDef, Controlled, FieldDef, FieldType::*, GroupDef, GroupLength, M, O, ROTATION, Repeat,
    SfSyntax, Tail, field, flag, reserved, rest,
};
use crate::introducer::SfId;

const CFC: SfId = SfId([0xD3, 0xA7, 0x8A]);
const CPC: SfId = SfId([0xD3, 0xA7, 0x87]);
const FNC: SfId = SfId([0xD3, 0xA7, 0x89]);

const fn sf(id: u32, fields: &'static [FieldDef], tail: Tail) -> SfSyntax {
    let [_, a, b, c] = id.to_be_bytes();
    SfSyntax {
        id: SfId([a, b, c]),
        fields,
        tail,
        content: None,
    }
}

const fn group(length: GroupLength, fields: &'static [FieldDef]) -> GroupDef {
    GroupDef {
        length,
        fields,
        triplets: false,
        repeat: None,
    }
}

/// Character use flags of the CPC default character and of each CPI group
/// (pp. 135, 141).
static USE_FLAGS: &[BitDef] = &[
    flag(
        0,
        "Invalid Coded Character",
        &[(0, "Valid coded character"), (1, "Invalid coded character")],
    ),
    flag(
        1,
        "No Presentation",
        &[(0, "Character is printed"), (1, "Character is not printed")],
    ),
    flag(
        2,
        "No Increment",
        &[
            (0, "Print position is incremented"),
            (1, "Print position is not incremented"),
        ],
    ),
];

static CFI_GROUP: GroupDef = group(
    GroupLength::Control,
    &[
        field(0, 8, Char, "FCSName", "Font Character Set Name", M),
        field(8, 8, Char, "CPName", "Code Page Name", M),
        field(
            16,
            2,
            Ubin,
            "SVSize",
            "Specified Vertical Font Size, in 20ths of a point",
            M,
        ),
        field(
            18,
            2,
            Ubin,
            "SHScale",
            "Specified Horizontal Scale Factor, in 20ths of a point",
            M,
        ),
        reserved(20, 4, M),
        field(
            24,
            1,
            Ubin,
            "Section",
            "Section Number: X'00' single-byte, X'41'–X'FE' double-byte raster",
            M,
        ),
    ],
);

const GCGID: FieldDef = field(0, 8, Char, "GCGID", "Graphic Character Global ID", M);
const PRT_FLAGS: FieldDef = field(
    8,
    1,
    Bits(USE_FLAGS),
    "PrtFlags",
    "Graphic Character Use Flags",
    M,
);

const UNICODE_SCALAR: &[FieldDef] = &[field(
    0,
    4,
    Ubin,
    "Unicode scalar",
    "Unicode scalar value mapped to the code point",
    O,
)];

/// Unicode scalar values after a CPI count (p. 140).
const fn unicode(offset: u16) -> Repeat {
    Repeat {
        offset,
        size: 4,
        first: 1,
        label: "Unicode scalar value",
        fields: UNICODE_SCALAR,
    }
}

static UNICODE_1: Repeat = unicode(11);
static UNICODE_2: Repeat = unicode(12);

/// CPI groups by CPC byte 9 (p. 135): single- or double-byte code points,
/// with Unicode mappings for X'FE' and X'FF'.
static CPI_1: GroupDef = group(
    GroupLength::Fixed(10),
    &[
        GCGID,
        PRT_FLAGS,
        field(9, 1, Ubin, "CodePoint", "Code Point", M),
    ],
);
static CPI_2: GroupDef = group(
    GroupLength::Fixed(11),
    &[
        GCGID,
        PRT_FLAGS,
        field(9, 2, Ubin, "CodePoint", "Code Point", M),
    ],
);
static CPI_1U: GroupDef = GroupDef {
    length: GroupLength::Counted { at: 10, unit: 4 },
    fields: &[
        GCGID,
        PRT_FLAGS,
        field(9, 1, Ubin, "CodePoint", "Code Point", M),
        field(10, 1, Ubin, "Count", "Number of Unicode scalar values", O),
    ],
    triplets: false,
    repeat: Some(&UNICODE_1),
};
static CPI_2U: GroupDef = GroupDef {
    length: GroupLength::Counted { at: 11, unit: 4 },
    fields: &[
        GCGID,
        PRT_FLAGS,
        field(9, 2, Ubin, "CodePoint", "Code Point", M),
        field(11, 1, Ubin, "Count", "Number of Unicode scalar values", O),
    ],
    triplets: false,
    repeat: Some(&UNICODE_2),
};

static FNI_GROUP: GroupDef = group(
    GroupLength::Control,
    &[
        GCGID,
        field(8, 2, Ubin, "CharInc", "Character Increment", M),
        field(10, 2, Sbin, "AscendHt", "Ascender Height", O),
        field(12, 2, Sbin, "DescendDp", "Descender Depth", O),
        field(14, 2, Reserved, "Reserved", "Reserved for future use", O),
        field(16, 2, Ubin, "FNMCnt", "FNM Index", O),
        field(18, 2, Sbin, "ASpace", "A-Space", O),
        field(20, 2, Ubin, "BSpace", "B-space", O),
        field(22, 2, Sbin, "CSpace", "C-Space", O),
        field(24, 2, Reserved, "Reserved", "Reserved for future use", O),
        field(26, 2, Sbin, "BaseOset", "Baseline Offset", O),
    ],
);

static FNM_GROUP: GroupDef = group(
    GroupLength::Control,
    &[
        field(0, 2, Ubin, "CharBoxWd", "Character Box Width", M),
        field(2, 2, Ubin, "CharBoxHt", "Character Box Height", M),
        field(4, 4, Ubin, "PatDOset", "Pattern Data Offset", M),
    ],
);

static FNO_GROUP: GroupDef = group(
    GroupLength::Control,
    &[
        reserved(0, 2, M),
        field(2, 2, Code(ROTATION), "CharRot", "Character Rotation", M),
        field(4, 2, Sbin, "MaxBOset", "Maximum Baseline Offset", M),
        field(6, 2, Ubin, "MaxCharInc", "Maximum Character Increment", M),
        field(8, 2, Ubin, "SpCharInc", "Space Character Increment", M),
        field(10, 2, Ubin, "MaxBExt", "Maximum Baseline Extent", M),
        field(
            12,
            1,
            Bits(&[
                BitDef {
                    first: 0,
                    width: 3,
                    name: "Font Index Number",
                    values: &[
                        (0, "First FNI"),
                        (1, "Second FNI"),
                        (2, "Third FNI"),
                        (3, "Fourth FNI"),
                    ],
                },
                flag(4, "Kerning", &[(0, "No kerning data"), (1, "Kerning data")]),
                flag(
                    5,
                    "Uniform A-space",
                    &[(0, "Minimum A-space"), (1, "Uniform A-space")],
                ),
                flag(
                    6,
                    "Uniform Baseline Offset",
                    &[
                        (0, "Maximum baseline offset"),
                        (1, "Uniform baseline offset"),
                    ],
                ),
                flag(
                    7,
                    "Uniform Character Increment",
                    &[
                        (0, "Maximum character increment"),
                        (1, "Uniform character increment"),
                    ],
                ),
            ]),
            "OrntFlgs",
            "Orientation Control Flags",
            M,
        ),
        reserved(13, 1, M),
        field(14, 2, Ubin, "EmSpInc", "Em-Space Increment", M),
        reserved(16, 2, M),
        field(18, 2, Ubin, "FigSpInc", "Figure Space Increment", M),
        field(20, 2, Ubin, "NomCharInc", "Nominal Character Increment", M),
        field(22, 2, Ubin, "DefBInc", "Default Baseline Increment", M),
        field(24, 2, Sbin, "MinASp", "Minimum A-Space", M),
    ],
);

static FNP_GROUP: GroupDef = group(
    GroupLength::Control,
    &[
        reserved(0, 2, M),
        field(2, 2, Sbin, "LcHeight", "Lowercase Height", M),
        field(4, 2, Sbin, "CapMHt", "Cap-M Height", M),
        field(6, 2, Sbin, "MaxAscHt", "Maximum Ascender Height", M),
        field(8, 2, Sbin, "MaxDesDp", "Maximum Descender Depth", M),
        reserved(10, 5, M),
        field(15, 1, Ubin, "Retired", "Retired Parameter", M),
        reserved(16, 1, M),
        field(17, 2, Ubin, "UscoreWd", "Underscore Width (units)", M),
        field(19, 1, Ubin, "UscoreWdf", "Underscore Width (fraction)", M),
        field(20, 2, Sbin, "UscorePos", "Underscore Position", M),
    ],
);

const fn controlled(
    control: SfId,
    offset: u16,
    default: u8,
    formats: &'static [(Option<u8>, &'static GroupDef)],
) -> Controlled {
    Controlled {
        control,
        offset,
        default,
        formats,
    }
}

// Default values: the only value or the default the reference gives.
static CFI_GROUPS: Controlled = controlled(CFC, 0, 0x19, &[(None, &CFI_GROUP)]);
static CPI_GROUPS: Controlled = controlled(
    CPC,
    9,
    0x0A,
    &[
        (Some(0x0A), &CPI_1),
        (Some(0x0B), &CPI_2),
        (Some(0xFE), &CPI_1U),
        (Some(0xFF), &CPI_2U),
    ],
);
static FNI_GROUPS: Controlled = controlled(FNC, 15, 0x1C, &[(None, &FNI_GROUP)]);
static FNM_GROUPS: Controlled = controlled(FNC, 21, 0x08, &[(None, &FNM_GROUP)]);
static FNO_GROUPS: Controlled = controlled(FNC, 14, 0x1A, &[(None, &FNO_GROUP)]);
static FNP_GROUPS: Controlled = controlled(FNC, 20, 0x16, &[(None, &FNP_GROUP)]);

static UNIT_BASES: &[(u32, &str)] = &[
    (0x00, "Fixed metrics, 10 inches"),
    (0x02, "Relative metrics"),
];

#[rustfmt::skip]
pub(super) static FOCA_SYNTAX: &[SfSyntax] = &[
    // CPI, p. 140.
    sf(0xD38C87, &[], Tail::Controlled(&CPI_GROUPS)),
    // FNI, p. 160.
    sf(0xD38C89, &[], Tail::Controlled(&FNI_GROUPS)),
    // CFI, p. 131.
    sf(0xD38C8A, &[], Tail::Controlled(&CFI_GROUPS)),
    // FNM, p. 164.
    sf(0xD3A289, &[], Tail::Controlled(&FNM_GROUPS)),
    // CPD, p. 138.
    sf(0xD3A687, &[
        field(0, 32, Char, "CPDesc", "Code Page Description", M),
        field(32, 2, Ubin, "GCGIDLen", "Graphic Character GID Length", M),
        field(34, 4, Ubin, "NumCdPts", "Number of Coded Graphic Characters Assigned", M),
        field(38, 2, Ubin, "GCSGID", "Graphic Character Set GID; X'0000' or X'FFFF': none assigned", M),
        field(40, 2, Ubin, "CPGID", "Code Page Global Identifier; X'0000' or X'FFFF': none assigned", M),
        field(42, 2, Code(&[
            (0x0000, "No encoding scheme specified"),
            (0x0100, "Single-byte, encoding not specified"),
            (0x0200, "Double-byte, encoding not specified"),
            (0x2100, "Single-byte IBM-PC Data"),
            (0x6100, "Single-byte EBCDIC Presentation"),
            (0x6200, "Double-byte EBCDIC Presentation"),
            (0x8200, "Double-byte UCS Presentation"),
        ]), "EncScheme", "Encoding Scheme", O),
    ], Tail::None),
    // FND, p. 152.
    sf(0xD3A689, &[
        field(0, 32, Char, "TypeFcDesc", "Typeface Description", M),
        field(32, 1, Code(&[
            (0x01, "Ultralight"),
            (0x02, "Extralight"),
            (0x03, "Light"),
            (0x04, "Semilight"),
            (0x05, "Medium (normal)"),
            (0x06, "Semibold"),
            (0x07, "Bold"),
            (0x08, "Extrabold"),
            (0x09, "Ultrabold"),
        ]), "FtWtClass", "Weight Class", M),
        field(33, 1, Code(&[
            (0x01, "Ultracondensed"),
            (0x02, "Extracondensed"),
            (0x03, "Condensed"),
            (0x04, "Semicondensed"),
            (0x05, "Medium (normal)"),
            (0x06, "Semiexpanded"),
            (0x07, "Expanded"),
            (0x08, "Extraexpanded"),
            (0x09, "Ultraexpanded"),
        ]), "FtWdClass", "Width Class", M),
        field(34, 2, Ubin, "MaxPtSize", "Maximum Vertical Size, in 10ths of a point", M),
        field(36, 2, Ubin, "NomPtSize", "Nominal Vertical Size, in 10ths of a point", M),
        field(38, 2, Ubin, "MinPtSize", "Minimum Vertical Size, in 10ths of a point", M),
        field(40, 2, Ubin, "MaxHSize", "Maximum Horizontal Size, in 20ths of a point", M),
        field(42, 2, Ubin, "NomHSize", "Nominal Horizontal Size, in 20ths of a point", M),
        field(44, 2, Ubin, "MinHSize", "Minimum Horizontal Size, in 20ths of a point", M),
        field(46, 1, Code(&[]), "DsnGenCls", "Design General Class (ISO)", M),
        field(47, 1, Code(&[]), "DsnSubCls", "Design Subclass (ISO)", M),
        field(48, 1, Code(&[]), "DsnSpcGrp", "Design Specific Group (ISO)", M),
        reserved(49, 15, M),
        field(64, 2, Bits(&[
            flag(0, "Italic", &[(0, "Not italic"), (1, "Italic")]),
            flag(1, "Underscored", &[(0, "Not underscored"), (1, "Underscored")]),
            flag(3, "Hollow", &[(0, "Solid"), (1, "Hollow")]),
            flag(4, "Overstruck", &[(0, "Not overstruck"), (1, "Overstruck")]),
        ]), "FtDsFlags", "Font Design Flags", M),
        reserved(66, 10, M),
        field(76, 2, Ubin, "GCSGID", "Graphic Character Set GID; X'0000' or X'FFFF': no information", M),
        field(78, 2, Ubin, "FGID", "Font Typeface GID; X'0000' or X'FFFF': no information", M),
    ], Tail::Triplets),
    // CPC, p. 134.
    sf(0xD3A787, &[
        field(0, 8, Char, "DefCharID", "Default Graphic Character Global ID", M),
        field(8, 1, Bits(USE_FLAGS), "PrtFlags", "Default Character Use Flags", M),
        field(9, 1, Code(&[
            (0x0A, "Single-byte Code Page"),
            (0x0B, "Double-byte Code Page"),
            (0xFE, "Single-byte Code Page including Unicode scalar values"),
            (0xFF, "Double-byte Code Page including Unicode scalar values"),
        ]), "CPIRGLen", "CPI Repeating Group Length", M),
        field(10, 1, Ubin, "VSCharSN", "Space Character Section Number", M),
        field(11, 1, Ubin, "VSChar", "Space Character Code Point", M),
        field(12, 1, Bits(&[
            flag(0, "Sort Order", &[
                (0, "CPI groups in ascending character ID order"),
                (1, "CPI groups in ascending code point order"),
            ]),
            flag(4, "Variable Space Enable", &[
                (0, "SVI control sequences are ignored"),
                (1, "Variable space increment is used"),
            ]),
        ]), "VSFlags", "Code Page Use Flags", M),
        field(13, 4, Ubin, "Unicode scalar value", "Unicode scalar value of the default character (CPIRGLen X'FE' or X'FF')", O),
    ], Tail::None),
    // FNC, p. 146.
    sf(0xD3A789, &[
        field(0, 1, Ubin, "Retired", "Retired Parameter", M),
        field(1, 1, Code(&[
            (0x05, "Laser Matrix N-bit Wide"),
            (0x1E, "CID Keyed font (Type 0)"),
            (0x1F, "PFB (Type 1)"),
        ]), "PatTech", "Pattern Technology Identifier", M),
        reserved(2, 1, M),
        field(3, 1, Bits(&[
            flag(0, "MICR", &[(0, "Normal printing"), (1, "MICR printing")]),
            flag(1, "Extension Font", &[(0, "Complete Font"), (1, "Extension Font")]),
            flag(6, "Uniform Character Box Font", &[
                (0, "The raster pattern size varies"),
                (1, "The raster pattern size is uniform"),
            ]),
        ]), "FntFlags", "Font Use Flags", M),
        field(4, 1, Code(UNIT_BASES), "XUnitBase", "Font-metric unit base, X", M),
        field(5, 1, Code(UNIT_BASES), "YUnitBase", "Font-metric unit base, Y", M),
        field(6, 2, Ubin, "XftUnits", "Font-metric units per unit base, X", M),
        field(8, 2, Ubin, "YftUnits", "Font-metric units per unit base, Y", M),
        field(10, 2, Ubin, "MaxBoxWd", "Maximum Character Box Width", M),
        field(12, 2, Ubin, "MaxBoxHt", "Maximum Character Box Height", M),
        field(14, 1, Ubin, "FNORGLen", "FNO Repeating Group Length", M),
        field(15, 1, Ubin, "FNIRGLen", "FNI Repeating Group Length", M),
        field(16, 1, Code(&[
            (0x00, "1-Byte Alignment"),
            (0x02, "4-Byte Alignment"),
            (0x03, "8-Byte Alignment"),
        ]), "PatAlign", "Pattern Data Alignment Code", M),
        field(17, 3, Ubin, "RPatDCnt", "Raster Pattern Data Count", M),
        field(20, 1, Ubin, "FNPRGLen", "FNP Repeating Group Length", M),
        field(21, 1, Code(&[(0x00, "No Raster Data"), (0x08, "Raster Data")]), "FNMRGLen", "FNM Repeating Group Length", M),
        field(22, 1, Code(&[(0x00, "Shape resolution, 10 inches")]), "ResXUBase", "Shape resolution unit base, X", O),
        field(23, 1, Code(&[(0x00, "Shape resolution, 10 inches")]), "ResYUBase", "Shape resolution unit base, Y", O),
        field(24, 2, Ubin, "XfrUnits", "Shape resolution units per unit base, X; 0: none provided", O),
        field(26, 2, Ubin, "YfrUnits", "Shape resolution units per unit base, Y; 0: none provided", O),
        field(28, 4, Ubin, "OPatDCnt", "Outline Pattern Data Count", O),
        reserved(32, 3, O),
        field(35, 1, Ubin, "FNNRGLen", "FNN Repeating Group Length", O),
        field(36, 4, Ubin, "FNNDCnt", "FNN Data Count", O),
        field(40, 2, Ubin, "FNNMapCnt", "FNN Name Count", O),
    ], Tail::Triplets),
    // CFC, p. 130.
    sf(0xD3A78A, &[
        field(0, 1, Ubin, "CFIRGLen", "CFI Repeating Group Length", M),
        field(1, 1, Ubin, "Retired", "Retired Parameter", M),
    ], Tail::Triplets),
    // BCP, p. 126.
    sf(0xD3A887, &[field(0, 8, Char, "CPName", "Code Page Name", O)], Tail::Triplets),
    // BFN, p. 128.
    sf(0xD3A889, &[field(0, 8, Char, "CSName", "Font Character Set Name", O)], Tail::Triplets),
    // BCF, p. 125.
    sf(0xD3A88A, &[field(0, 8, Char, "CFName", "Coded Font Name", O)], Tail::None),
    // ECP, p. 144.
    sf(0xD3A987, &[field(0, 8, Char, "CPName", "Code Page Name", O)], Tail::None),
    // EFN, p. 145.
    sf(0xD3A989, &[field(0, 8, Char, "CSName", "Font Character Set Name", O)], Tail::None),
    // ECF, p. 143.
    sf(0xD3A98A, &[field(0, 8, Char, "CFName", "Coded Font Name", O)], Tail::None),
    // FNN, p. 165: the GCGID groups and the technology-specific names are kept
    // as one field; FNC bytes 35–41 give their sizes.
    sf(0xD3AB89, &[
        field(0, 1, Code(&[(0x02, "EBCDIC GCGID")]), "IBM format", "IBM character ID format", M),
        field(1, 1, Code(&[(0x05, "CMAP binary code point, used with CID-keyed fonts")]), "Technology", "Technology-specific character ID format", M),
        rest(2, Undf, "Name map", "GCGID repeating groups, then technology-specific identifiers", O),
    ], Tail::None),
    // FNP, p. 172.
    sf(0xD3AC89, &[], Tail::Controlled(&FNP_GROUPS)),
    // FNO, p. 168.
    sf(0xD3AE89, &[], Tail::Controlled(&FNO_GROUPS)),
    // FNG, p. 156: raster patterns or outline font data, which may cross into
    // the next FNG.
    sf(0xD3EE89, &[rest(0, Undf, "PatData", "Pattern data", M)], Tail::None),
];
