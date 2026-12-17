// Transcribed from the syntax tables of MO:DCA 11 ch. 6, at the pages given in
// `triplet_table.rs`. Offsets count from Tlength. Sorted by ID (checked by a test).

use super::bcoca;
use super::linedata::TEXT_ORIENTATION;
use super::syntax::{
    BitDef, FieldType::*, M, O, ROTATION, Repeat, TripletSyntax, UNIT_BASE, field, flag, reserved,
    rest,
};

static FQN_TYPES: &[(u32, &str)] = &[
    (0x01, "Replace First GID name"),
    (0x07, "Font Family Name"),
    (0x08, "Font Typeface Name"),
    (0x09, "MO:DCA Resource Hierarchy Reference"),
    (0x0A, "Begin Resource Group Reference"),
    (0x0B, "Attribute GID"),
    (0x0C, "Process Element GID"),
    (0x0D, "Begin Page Group Reference"),
    (0x11, "Media Type Reference"),
    (0x12, "Media Destination Reference"),
    (0x41, "Color Management Resource (CMR) Reference"),
    (0x6E, "Data-object Font Base Font Identifier"),
    (0x7E, "Data-object Font Linked Font Identifier"),
    (0x83, "Begin Document Reference"),
    (0x84, "Resource Object Reference"),
    (0x85, "Code Page Name Reference"),
    (0x86, "Font Character Set Name Reference"),
    (0x87, "Begin Page Reference"),
    (0x8D, "Begin Medium Map Reference"),
    (0x8E, "Coded Font Name Reference"),
    (0x98, "Begin Document Index Reference"),
    (0xB0, "Begin Overlay Reference"),
    (0xBE, "Data Object Internal Resource Reference"),
    (0xCA, "Index Element GID"),
    (0xCE, "Other Object Data Reference"),
    (0xDE, "Data Object External Resource Reference"),
    (0xEE, "Tertiary Data Object External Resource Reference"),
];

/// X'10' StrucFlgs (p. 380).
static STRUC_FLAGS: &[BitDef] = &[
    BitDef {
        first: 0,
        width: 2,
        name: "Object Container (BOC/EOC)",
        values: &[
            (
                0b01,
                "The object data is not carried in a MO:DCA object container",
            ),
            (
                0b10,
                "The container structure of the object data is unknown",
            ),
            (
                0b11,
                "The object data is carried in a MO:DCA object container",
            ),
        ],
    },
    BitDef {
        first: 2,
        width: 2,
        name: "Object environment group (OEG)",
        values: &[
            (0b01, "Object container does not include an OEG"),
            (
                0b10,
                "It is not known whether the object structure includes an OEG",
            ),
            (0b11, "Object container includes an OEG for the object data"),
        ],
    },
    BitDef {
        first: 4,
        width: 2,
        name: "Object Container Data (OCD) structured fields",
        values: &[
            (0b01, "Object data is not carried in OCD structured fields"),
            (
                0b10,
                "It is not known whether the object data is carried in OCD structured fields",
            ),
            (0b11, "Object data is carried in OCD structured fields"),
        ],
    },
];

/// X'1F' FtDsFlags (p. 386).
static FONT_DS_FLAGS: &[BitDef] = &[
    flag(
        0,
        "Italic characters",
        &[
            (0, "Font contains no italic characters"),
            (1, "Font contains italic characters"),
        ],
    ),
    flag(
        1,
        "Underscored characters",
        &[
            (0, "Font contains no underscored characters"),
            (1, "Font contains underscored characters"),
        ],
    ),
    flag(
        3,
        "Hollow characters",
        &[
            (0, "Font contains no hollow characters"),
            (1, "Font contains hollow characters"),
        ],
    ),
    flag(
        4,
        "Overstruck characters",
        &[
            (0, "Font contains no overstruck characters"),
            (1, "Font contains overstruck characters"),
        ],
    ),
    flag(
        5,
        "Proportionally spaced characters",
        &[
            (0, "Font contains uniformly spaced characters"),
            (1, "Font contains proportionally spaced characters"),
        ],
    ),
    flag(
        6,
        "Pairwise kerned characters",
        &[
            (0, "Font contains no pairwise kerned characters"),
            (1, "Font contains pairwise kerned characters"),
        ],
    ),
    flag(
        7,
        "Definition of FtDsFlags when bits 0–6 are B'0'",
        &[
            (0, "Parameter is not specified"),
            (1, "Parameter is specified"),
        ],
    ),
];

/// X'1F' FtUsFlags (p. 387).
static FONT_US_FLAGS: &[BitDef] = &[
    flag(
        1,
        "Font type",
        &[(0, "Bitmapped font"), (1, "Outline or vector font")],
    ),
    flag(
        2,
        "Transform font",
        &[
            (0, "Font will not be transformed"),
            (1, "Font may be transformed"),
        ],
    ),
];

/// X'8B' DOFtFlgs (p. 465).
static DATA_OBJECT_FONT_FLAGS: &[BitDef] = &[
    flag(
        0,
        "MICR print",
        &[
            (0, "The font is to be used for non-MICR printing"),
            (1, "The font is to be used for MICR printing"),
        ],
    ),
    flag(
        1,
        "Location of font in resource hierarchy",
        &[
            (
                0,
                "The font and its linked fonts can be located anywhere in the resource hierarchy",
            ),
            (
                1,
                "The font and its linked fonts are in the print file resource group",
            ),
        ],
    ),
];

const fn triplet(id: u8, fields: &'static [super::syntax::FieldDef]) -> TripletSyntax {
    TripletSyntax {
        id,
        qualifier: None,
        variant: 0,
        fields,
        repeat: None,
    }
}

/// Fields, then `repeat` up to the triplet's end.
const fn repeating(
    id: u8,
    fields: &'static [super::syntax::FieldDef],
    repeat: &'static Repeat,
) -> TripletSyntax {
    let mut t = triplet(id, fields);
    t.repeat = Some(repeat);
    t
}

/// X'71': two-byte keywords (p. 433).
static MIXING_RULES: Repeat = Repeat {
    offset: 2,
    size: 2,
    first: 1,
    label: "Mixing rule",
    fields: &[
        field(
            0,
            1,
            Code(&[
                (0x70, "Background on background"),
                (0x71, "Background on foreground"),
                (0x72, "Foreground on background"),
                (0x73, "Foreground on foreground"),
            ]),
            "Keyword",
            "Mixing type",
            M,
        ),
        field(
            1,
            1,
            Code(&[
                (0x01, "Overpaint"),
                (0x02, "Underpaint"),
                (0x03, "Blend"),
                (0xFF, "MO:DCA default mixing rule"),
            ]),
            "Value",
            "Mixing rule",
            M,
        ),
    ],
};

/// X'85' (p. 449).
static FINISHING_POSITIONS: Repeat = Repeat {
    offset: 9,
    size: 2,
    first: 1,
    label: "Position",
    fields: &[field(
        0,
        2,
        Ubin,
        "OpPos",
        "Operation position on finishing operation axis in millimeters",
        M,
    )],
};

/// X'50' (p. 412).
static ENCODING_SCHEMES: &[(u32, &str)] = &[
    (
        0x0000,
        "Not specified; presentation environment default encoding",
    ),
    (0x0100, "Presentation environment default SBCS encoding"),
    (0x0200, "Presentation environment default DBCS encoding"),
    (0x2100, "PC-Data SBCS (ASCII-based)"),
    (0x3100, "PC-Display SBCS (ASCII-based)"),
    (0x6100, "EBCDIC Presentation SBCS"),
    (0x6200, "EBCDIC Presentation DBCS"),
    (0x7200, "UTF-16, including surrogates"),
    (0x7807, "UTF-8"),
    (0x8200, "Unicode Presentation; byte order is big endian"),
];

/// X'8C' LocFlgs (p. 470).
static LOCALE_FLAGS: &[BitDef] = &[
    BitDef {
        first: 1,
        width: 3,
        name: "Language code syntax",
        values: &[
            (0b000, "Language code is not specified"),
            (0b010, "Two-character language identifier (ISO 639-1)"),
            (0b011, "Three-character language identifier (ISO 639-2)"),
        ],
    },
    flag(
        4,
        "Script code",
        &[
            (0, "Script code is not specified"),
            (1, "Four-character script identifier (ISO 15924)"),
        ],
    ),
    BitDef {
        first: 5,
        width: 3,
        name: "Region code syntax",
        values: &[
            (0b000, "Region code is not specified"),
            (0b010, "Two-character region identifier (ISO 3166-1)"),
            (0b011, "Three-character region identifier (ISO 3166-1)"),
        ],
    },
];

/// X'95' (p. 476).
static RENDERING_INTENT: &[(u32, &str)] = &[
    (0x00, "perceptual"),
    (0x01, "media-relative colorimetric"),
    (0x02, "saturation"),
    (0x03, "ICC-absolute colorimetric"),
    (0xFF, "not specified"),
];

/// A form selected by byte 2, defined by `triplet_variants(id)[variant]`.
const fn form(
    id: u8,
    qualifier: u8,
    variant: u8,
    fields: &'static [super::syntax::FieldDef],
) -> TripletSyntax {
    TripletSyntax {
        id,
        qualifier: Some(qualifier),
        variant,
        fields,
        repeat: None,
    }
}

#[rustfmt::skip]
pub(super) static TRIPLET_SYNTAX: &[TripletSyntax] = &[
    // p. 362: GCSGID/CPGID form, or CCSID form when GCSGID is X'0000'.
    triplet(0x01, &[
        field(2, 2, Code(&[(0x0000, "CCSID form"), (0xFFFF, "All characters in the code page")]), "GCSGID",
            "Graphic Character Set Global Identifier, or X'0000' for the CCSID form", M),
        field(4, 2, Code(&[]), "CPGID/CCSID", "Code Page Global Identifier, or CCSID in the CCSID form", M),
    ]),
    // p. 365.
    triplet(0x02, &[
        field(2, 1, Code(FQN_TYPES), "FQNType", "Specifies how the GID will be used", M),
        field(3, 1, Code(&[(0x00, "Character string"), (0x10, "OID"), (0x20, "URL")]), "FQNFmt", "Specifies the GID format", M),
        rest(4, Gid, "FQName", "GID of the MO:DCA construct", M),
    ]),
    // p. 375.
    triplet(0x04, &[
        field(2, 1, Code(&[
            (0x00, "Position"),
            (0x10, "Position and trim"),
            (0x20, "Scale to fit"),
            (0x30, "Center and trim"),
            (0x41, "Migration mapping"),
            (0x42, "Migration mapping"),
            (0x50, "Migration mapping"),
            (0x60, "Scale to fill"),
            (0x70, "UP3i Print Data mapping"),
        ]), "MapValue", "Data object mapping option", M),
    ]),
    // p. 378.
    triplet(0x10, &[
        reserved(2, 1, M),
        field(3, 1, Code(&[
            (0x01, "Time-invariant paginated presentation object"),
            (0x10, "Time-variant presentation object"),
            (0x20, "Executable program (non-presentation object)"),
            (0x30, "Set-up file (non-presentation object); document level"),
            (0x40, "Secondary or tertiary Resource"),
            (0x41, "Data-object font"),
            (0x50, "Metadata Object (non-presentation object)"),
        ]), "ObjClass", "Specifies the object class", M),
        reserved(4, 2, M),
        field(6, 2, Bits(STRUC_FLAGS), "StrucFlgs", "Provides information on the structure of the object container", M),
        field(8, 16, Code(&[]), "RegObjId", "MO:DCA-registered ASN.1 object identifier (OID) for object type", M),
        field(24, 32, Char, "ObjTpName", "Name of the object type", O),
        field(56, 8, Char, "ObjLev", "Release level or version number of the object type", O),
        field(64, 32, Char, "CompName", "Name of company or organization that owns object definition", O),
    ]),
    // p. 382. The set's meaning depends on its type; the codes do not overlap.
    triplet(0x18, &[
        field(2, 1, Code(&[(0x01, "Presentation"), (0x05, "Archive/Presentation")]), "IStype", "Specifies the type of interchange set", M),
        field(3, 2, Code(&[
            (0x0001, "MO:DCA AFP/A"),
            (0x0900, "MO:DCA IS/1"),
            (0x0980, "MO:DCA IS/1 + Function Set(s)"),
            (0x0C00, "Retired value"),
            (0x0D00, "MO:DCA IS/3"),
            (0x0D01, "MO:DCA AFP/A, MO:DCA IS/3"),
            (0x0D80, "MO:DCA IS/3 + Function Set(s)"),
        ]), "ISid", "Interchange set identifier", M),
    ]),
    // p. 586.
    triplet(0x1D, &[
        field(2, 2, Code(ROTATION), "IAxis", "Specifies the orientation of the Inline axis", M),
        field(4, 2, Code(ROTATION), "BAxis", "Specifies the orientation of the Baseline axis", M),
    ]),
    // p. 384.
    triplet(0x1F, &[
        field(2, 1, Code(&[
            (0x00, "Not specified"), (0x01, "Ultra-light"), (0x02, "Extra-light"), (0x03, "Light"),
            (0x04, "Semi-light"), (0x05, "Medium (normal)"), (0x06, "Semi-bold"), (0x07, "Bold"),
            (0x08, "Extra-bold"), (0x09, "Ultra-bold"),
        ]), "FtWtClass", "Specifies character stroke thickness", M),
        field(3, 1, Code(&[
            (0x00, "Not specified"), (0x01, "Ultra-condensed"), (0x02, "Extra-condensed"), (0x03, "Condensed"),
            (0x04, "Semi-condensed"), (0x05, "Medium (normal)"), (0x06, "Semi-expanded"), (0x07, "Expanded"),
            (0x08, "Extra-expanded"), (0x09, "Ultra-expanded"),
        ]), "FtWdClass", "Specifies character width-to-height ratio", M),
        field(4, 2, Ubin, "FtHeight", "Specifies vertical font size in 1440ths of an inch (20ths of a point)", M),
        field(6, 2, Ubin, "FtWidth", "Specifies horizontal font size in 1440ths of an inch (20ths of a point)", M),
        field(8, 1, Bits(FONT_DS_FLAGS), "FtDsFlags", "Qualifies the type of font characters", M),
        field(9, 10, Reserved, "Reserved", "Reserved; not checked", O),
        field(19, 1, Bits(FONT_US_FLAGS), "FtUsFlags", "Describes the font environment", O),
    ]),
    // p. 388.
    triplet(0x20, &[
        field(2, 2, Code(&[(0xFFFF, "All characters in the code page")]), "GCSGID", "Specifies the Graphic Character Set Global Identifier", M),
        field(4, 2, Code(&[]), "CPGID", "Specifies the Code Page Global Identifier", M),
    ]),
    // p. 389.
    triplet(0x21, &[
        field(2, 1, Code(&[
            (0x03, "Graphics (GOCA) object"),
            (0x05, "Bar Code (BCOCA) object"),
            (0x06, "Image (IOCA) object"),
            (0x40, "Font Character Set object"),
            (0x41, "Code Page object"),
            (0x42, "Coded Font object"),
            (0x92, "Object Container"),
            (0x9B, "Presentation Text (PTOCA) object with OEG"),
            (0xA8, "Document object"),
            (0xFB, "Page Segment object"),
            (0xFC, "Overlay object"),
            (0xFD, "Page Map (line data environments)"),
            (0xFE, "Form Map object"),
        ]), "ObjType", "Specifies the object type", M),
        field(3, 7, Code(&[]), "ConData", "Constant data", M),
    ]),
    // p. 391.
    triplet(0x22, &[
        field(2, 1, Code(&[(0x30, "IOB Reference (line data)"), (0x40, "Media Type resource"), (0x42, "Media Destination resource")]), "ResType", "Specifies the resource type", M),
        field(3, 4, Code(&[]), "ResLID", "Specifies the extended resource local ID", M),
    ]),
    // p. 393.
    triplet(0x24, &[
        field(2, 1, Code(&[(0x00, "Usage-dependent"), (0x02, "Page Overlay"), (0x05, "Coded Font")]), "ResType", "Specifies the resource type", M),
        field(3, 1, Code(&[]), "ResLID", "Specifies the resource local ID", M),
    ]),
    // p. 394.
    triplet(0x25, &[
        field(2, 1, Code(&[]), "ResSNum", "Specifies the resource section number", M),
    ]),
    // p. 395.
    triplet(0x26, &[
        field(2, 2, Code(ROTATION), "CharRot", "Specifies the clockwise character rotation", M),
    ]),
    // p. 589.
    triplet(0x27, &[
        field(2, 1, Code(&[
            (0x00, "Standard page origin, 0° rotation"),
            (0x01, "Lower left origin, 270° rotation"),
            (0x02, "Lower right origin, 180° rotation"),
            (0x03, "Upper right origin, 90° rotation"),
        ]), "TempOrient", "Location and orientation of coordinate system for object position and rotation", M),
    ]),
    // p. 396.
    triplet(0x2D, &[
        field(2, 4, Ubin, "DirByOff", "Byte offset from the beginning of the document; X'FFFFFFFF' without DirByHi: object is outside document", M),
        field(6, 4, Ubin, "DirByHi", "Byte offset, high-order bytes", O),
    ]),
    // p. 397.
    triplet(0x36, &[
        reserved(2, 2, M),
        rest(4, Char, "AttVal", "Attribute Value", O),
    ]),
    // p. 398.
    triplet(0x43, &[
        field(2, 1, Code(&[]), "DesPosID", "Specifies the associated Object Area Position structured field", M),
    ]),
    // p. 399.
    triplet(0x45, &[
        reserved(2, 1, M),
        field(3, 1, Code(&[
            (0x01, "Eject to new sheet"),
            (0x02, "Conditional eject to next partition"),
            (0x03, "Conditional eject to next front-side partition"),
            (0x04, "Conditional eject to next back-side partition"),
        ]), "EjCtrl", "Media eject controls", M),
    ]),
    // p. 593.
    triplet(0x46, &[
        field(2, 1, Code(&[(0x00, "Normal"), (0x01, "Annotation"), (0x02, "Redaction"), (0x03, "Highlight")]), "PgOvType", "Specifies the page overlay type", M),
        field(3, 1, Ubin, "Level", "The level of the overlay", O),
    ]),
    // p. 594.
    triplet(0x47, &[
        field(2, 1, Code(&[(0x00, "Low"), (0xFF, "High")]), "Frequency", "Frequency of use", M),
    ]),
    // p. 403.
    triplet(0x4B, &[
        field(2, 1, Code(UNIT_BASE), "XoaBase", "Presentation space unit base for the X axis", M),
        field(3, 1, Code(UNIT_BASE), "YoaBase", "Presentation space unit base for the Y axis", M),
        field(4, 2, Ubin, "XoaUnits", "Presentation space units per unit base for the X axis", M),
        field(6, 2, Ubin, "YoaUnits", "Presentation space units per unit base for the Y axis", M),
    ]),
    // p. 404.
    triplet(0x4C, &[
        field(2, 1, Code(&[(0x02, "Actual object area size")]), "SizeType", "Specifies the actual object area size to be used", M),
        field(3, 3, Ubin, "XoaSize", "Object area extent for the X axis", M),
        field(6, 3, Ubin, "YoaSize", "Object area extent for the Y axis", M),
    ]),
    // p. 405.
    triplet(0x4D, &[
        reserved(2, 1, M),
        field(3, 3, Sbin, "XarOset", "X-axis origin of the area", M),
        field(6, 3, Sbin, "YarOset", "Y-axis origin of the area", M),
        field(9, 3, Ubin, "XarSize", "Area extent for the X axis", M),
        field(12, 3, Ubin, "YarSize", "Area extent for the Y axis", M),
    ]),
    // p. 406.
    triplet(0x4E, &[
        reserved(2, 1, M),
        field(3, 1, Code(&[
            (0x01, "RGB"),
            (0x04, "CMYK"),
            (0x06, "Highlight color space"),
            (0x08, "CIELAB"),
            (0x40, "Standard OCA color space"),
        ]), "ColSpce", "Color space", M),
        reserved(4, 4, M),
        field(8, 1, Ubin, "ColSize1", "Number of bits in component 1", M),
        field(9, 1, Ubin, "ColSize2", "Number of bits in component 2", M),
        field(10, 1, Ubin, "ColSize3", "Number of bits in component 3", M),
        field(11, 1, Ubin, "ColSize4", "Number of bits in component 4", M),
        rest(12, Undf, "Color", "Color specification", M),
    ]),
    // p. 410.
    triplet(0x50, &[
        field(2, 2, Code(ENCODING_SCHEMES), "ESidCP", "Encoding Scheme Identifier for Code Page", M),
        field(4, 2, Code(ENCODING_SCHEMES), "ESidUD", "Encoding Scheme Identifier for User Data", O),
    ]),
    // p. 414.
    triplet(0x56, &[
        field(2, 4, Ubin, "PageNum", "Sequence Number of Page", M),
    ]),
    // p. 415.
    triplet(0x57, &[
        field(2, 4, Ubin, "ByteExt", "Byte Extent of Object", M),
        field(6, 4, Ubin, "BytExtHi", "Byte extent of object, high-order bytes", O),
    ]),
    // p. 416.
    triplet(0x58, &[
        field(2, 4, Ubin, "SFOff", "Structured field offset; X'FFFFFFFF' without SFOffHi: object is outside document", M),
        field(6, 4, Ubin, "SFOffHi", "Structured field offset, high-order bytes", O),
    ]),
    // p. 417.
    triplet(0x59, &[
        field(2, 4, Ubin, "SFExt", "Number of structured fields in object", M),
        field(6, 4, Ubin, "SFExtHi", "Number of structured fields in object, high-order bytes", O),
    ]),
    // p. 418.
    triplet(0x5A, &[
        field(2, 1, Code(&[(0xA8, "Document"), (0xAF, "Page or paginated object")]), "ObjTpe", "Object type to be counted", M),
        reserved(3, 1, M),
        field(4, 4, Ubin, "ObjOset", "Number of objects that precede the selected object in the document or print file", M),
        field(8, 4, Ubin, "ObjOstHi", "Number of objects that precede the selected object, high-order bytes", O),
    ]),
    // p. 421.
    triplet(0x5D, &[
        field(2, 2, Ubin, "Hscale", "Specifies the horizontal scale factor in 1440ths of an inch (20ths of a point)", M),
    ]),
    // p. 422.
    triplet(0x5E, &[
        field(2, 1, Code(&[(0xAF, "Page")]), "SubObj", "Subordinate object type", M),
        reserved(3, 1, M),
        field(4, 4, Ubin, "SObjNum", "Number of subordinate objects contained in this object", M),
        field(8, 4, Ubin, "SObjNmHi", "Number of subordinate objects, high-order bytes", O),
    ]),
    // p. 424.
    triplet(0x62, &[
        field(2, 1, Code(&[(0x00, "Creation"), (0x01, "Retired value"), (0x03, "Revision")]), "StampType", "Specifies the date and time stamp type", M),
        field(3, 1, Code(&[(0x40, "19xx")]), "THunYear", "Hundreds position and implied thousands position of year; X'F0'–X'F9': 20xx–29xx", M),
        field(4, 2, Code(&[]), "TenYear", "Tens and units position of year", M),
        field(6, 3, Code(&[]), "Day", "Day of year", M),
        field(9, 2, Code(&[]), "Hour", "Hour of day", M),
        field(11, 2, Code(&[]), "Minute", "Minute of hour", M),
        field(13, 2, Code(&[]), "Second", "Second of minute", M),
        field(15, 2, Code(&[]), "HundSec", "Hundredth of second", M),
    ]),
    // FOCA p. 180.
    form(0x63, 0x01, 0, &[
        field(2, 1, Code(&[(0x01, "CRC Resource Management")]), "FmtQual", "Format Qualifier", M),
        field(3, 2, Ubin, "RMValue", "Retired Resource Management value", M),
        field(5, 1, Bits(&[
            flag(0, "Private", &[(0, "Contains no privately owned information"), (1, "Contains privately owned information")]),
        ]), "ResClassFlg", "Resource Class Flags", M),
    ]),
    // FOCA p. 181.
    form(0x63, 0x02, 1, &[
        field(2, 1, Code(&[(0x02, "Font Resource Management")]), "FmtQual", "Format Qualifier", M),
        field(3, 4, Ubin, "RMValue", "Engineering Change (EC) information", M),
        field(7, 1, Code(&[]), "Year", "Thousands and hundreds position of the year; X'F0'–X'F9': 20xx–29xx", M),
        field(8, 2, Code(&[]), "Year", "Tens and units position of the year", M),
        field(10, 3, Code(&[]), "Day", "Day of the year", M),
        field(13, 2, Code(&[]), "Hour", "Hour of the day", M),
        field(15, 2, Code(&[]), "Minute", "Minute of the hour", M),
        field(17, 2, Code(&[]), "Second", "Second of the minute", M),
        field(19, 2, Code(&[]), "DecSec", "Hundredths of the second", M),
    ]),
    // FOCA p. 183.
    triplet(0x64, &[
        field(2, 1, Code(&[
            (0x00, "Reserved"),
            (0x01, "MVS"),
            (0x02, "VM"),
            (0x03, "PC"),
            (0x04, "VSE"),
        ]), "FmtQual", "System of origin", M),
        field(3, 8, Char, "HostID", "Host/System Identifier", M),
        field(11, 6, Char, "MediaID", "Media Identifier", M),
        field(17, 44, Char, "DataSID", "Data Set Identifier", M),
    ]),
    // p. 426.
    triplet(0x65, &[
        rest(2, Char, "Comment", "Text of the comment", M),
    ]),
    // p. 427.
    triplet(0x68, &[
        field(2, 1, Code(&[
            (0x00, "Portrait"),
            (0x01, "Landscape"),
            (0x02, "Reverse Portrait"),
            (0x03, "Reverse Landscape"),
            (0x04, "Portrait 90"),
            (0x05, "Landscape 90"),
        ]), "MedOrient", "Orientation of the medium presentation space", M),
    ]),
    // Line Data p. 110.
    triplet(0x69, &[
        field(2, 2, Code(&[]), "DescID", "Identifies a bar code symbol descriptor", M),
        field(4, 1, Bits(&[
            flag(0, "HRI", &[(0, "HRI is presented"), (1, "HRI is not presented")]),
            BitDef { first: 1, width: 2, name: "HRIPos", values: &[(0b00, "Default HRI position"), (0b01, "HRI below"), (0b10, "HRI above")] },
            flag(3, "Astrsk", &[(0, "Asterisk not presented"), (1, "Asterisk presented")]),
            flag(5, "SuppSym", &[(0, "Present bar code symbol"), (1, "Suppress presentation of symbol")]),
            flag(6, "TrlBlk", &[(0, "Do not suppress trailing blanks in data"), (1, "Suppress trailing blanks in data")]),
        ]), "SymbFlgs", "Bar code symbol flags", O),
        field(5, 2, Ubin, "BCWdth", "Desired symbol width", O),
        field(7, 1, Code(bcoca::TYPES), "BCType", "Bar code type", O),
        field(8, 1, Code(&[]), "BCMod", "Bar code modifier", O),
        field(9, 1, Code(&[(0xFF, "BCOCA default font")]), "FntLID", "Font local identifier", O),
        field(10, 2, Code(bcoca::COLORS), "Color", "Bar code color", O),
        field(12, 1, Ubin, "ModWdth", "Module width in mils", O),
        field(13, 2, Ubin, "ElmtHt", "Element Height in L-units", O),
        field(15, 1, Ubin, "Mult", "Height multiplier", O),
        field(16, 2, Ubin, "WE:NE", "Wide-to-narrow ratio", O),
    ]),
    // p. 429.
    triplet(0x6C, &[
        field(2, 1, Code(&[(0xDC, "Preprinted Form Overlay (PFO) object"), (0xDF, "Overlay object"), (0x5F, "Page Segment object (line data)")]), "ObjType", "Specifies the object type", M),
        field(3, 8, Char, "ObjName", "Name of the object", M),
        field(11, 3, Sbin, "XobjOset", "X axis origin for the object", M),
        field(14, 3, Sbin, "YobjOset", "Y axis origin for the object", M),
        field(17, 2, Code(ROTATION), "ObOrent", "The overlay's X-axis rotation from the X axis of the including presentation system", O),
    ]),
    // FOCA p. 185.
    triplet(0x6D, &[
        field(2, 2, Code(&[]), "GCSGID", "Graphic Character Set GID", M),
    ]),
    // p. 431.
    triplet(0x70, &[
        field(2, 1, Bits(&[
            flag(0, "Reset Flag", &[(0, "Do not reset to the color of the medium"), (1, "Reset to the color of the medium")]),
        ]), "BgMxFlag", "Background mixing flags", M),
    ]),
    // p. 433: keywords, all with the same values.
    repeating(0x71, &[], &MIXING_RULES),
    // p. 435.
    triplet(0x72, &[
        reserved(2, 1, M),
        field(3, 2, Ubin, "YearAD", "Year AD using Gregorian calendar", M),
        field(5, 1, Ubin, "Month", "Month of the year", M),
        field(6, 1, Ubin, "Day", "Day of the month", M),
        field(7, 1, Ubin, "Hour", "Hour of the day in 24-hour format", M),
        field(8, 1, Ubin, "Minute", "Minute of the hour", M),
        field(9, 1, Ubin, "Second", "Second of the minute", M),
        field(10, 1, Code(&[(0x00, "Coordinated Universal Time (UTC)"), (0x01, "Ahead of UTC"), (0x02, "Behind UTC")]), "TimeZone", "Relationship of time to UTC", M),
        field(11, 1, Ubin, "UTCDiffH", "Hours ahead of or behind UTC", M),
        field(12, 1, Ubin, "UTCDiffM", "Minutes ahead of or behind UTC", M),
    ]),
    // p. 598.
    triplet(0x73, &[
        reserved(2, 2, M),
    ]),
    // p. 437.
    triplet(0x74, &[
        reserved(2, 1, M),
        field(3, 1, Code(&[(0x00, "Deactivate toner saver"), (0x01, "Activate toner saver"), (0xFF, "Use device default toner saver setting")]), "TSvCtrl", "Specifies controls for the toner saver function", M),
        reserved(4, 2, M),
    ]),
    // p. 438.
    triplet(0x75, &[
        field(2, 1, Code(&[(0x01, "Stop presentation at point of first color exception and report exception"), (0x02, "Do not stop presentation because of color exceptions")]), "StpCoEx", "Color exception continuation rule", M),
        reserved(3, 1, M),
        field(4, 1, Code(&[(0x01, "Report color exception"), (0x02, "Do not report color exception")]), "RepCoEx", "Color exception reporting rule if exception does not stop presentation", M),
        reserved(5, 1, M),
        field(6, 1, Code(&[(0x01, "Any color substitution for color-value exceptions, presentation system defaults for CMR exceptions")]), "ColSub", "Substitution rule if exception does not stop presentation", M),
        reserved(7, 1, M),
    ]),
    // p. 441.
    triplet(0x78, &[
        field(2, 1, Code(&[(0x01, "Stop presentation at point of first font resolution exception and report exception"), (0x02, "Do not stop presentation because of font resolution exceptions")]), "StpFntEx", "Font resolution exception continuation rule", M),
        reserved(3, 4, M),
    ]),
    // FOCA p. 186.
    triplet(0x79, &[
        field(2, 1, Code(&[(0x00, "Fixed metrics, 10 inches")]), "UnitBase", "Metric technology unit base", M),
        field(3, 2, Ubin, "XUPUB", "Units per unit base in the X direction", M),
        field(5, 2, Ubin, "YUPUB", "Units per unit base in the Y direction", M),
        field(7, 2, Sbin, "H-uniform increment", "Uniform character increment value for horizontal writing", M),
        field(9, 2, Sbin, "V-uniform increment", "Uniform character increment value for vertical writing", M),
        field(11, 2, Sbin, "H-baseline adjustment", "Baseline offset adjustment value for horizontal writing", M),
        field(13, 2, Sbin, "V-baseline adjustment", "Baseline offset adjustment value for vertical writing", M),
    ]),
    // Line Data p. 118.
    triplet(0x7B, &[
        reserved(2, 1, M),
        rest(3, Undf, "AddParm", "Additional parameters for non-linear bar code symbols", M),
    ]),
    // Line Data p. 71.
    triplet(0x7C, &[
        field(2, 2, Ubin, "PageNum", "Initial page number", M),
        reserved(4, 1, M),
        field(5, 1, Code(&[(0x00, "Stop"), (0x01, "Resume"), (0x02, "Continue"), (0x03, "Reset")]), "CountCtr", "Page count control for Data Map", M),
        field(6, 1, Bits(&[
            flag(0, "Count control for MO:DCA pages", &[(0, "Do not count MO:DCA pages"), (1, "Count MO:DCA pages")]),
            flag(1, "Count control for constant pages", &[(0, "Do not count constant pages"), (1, "Count constant pages")]),
        ]), "CountFlgs", "Bits that specify additional page count controls", M),
    ]),
    // Line Data p. 140.
    triplet(0x7E, &[
        field(2, 1, Code(&[(0x01, "All parameters"), (0x02, "Start parameters"), (0x03, "End parameters")]), "ParmSpc", "Parameter specification", M),
        field(3, 2, Ubin, "Graphid", "ID for matching Start/End graphic pairs", M),
        field(5, 1, Code(&[
            (0x01, "Horizontal line at current position"),
            (0x02, "Vertical line at current position"),
            (0x03, "Diagonal line at current position"),
            (0x04, "Full Arc at current position"),
            (0x05, "Box at current position"),
        ]), "GrPrim", "Graphics primitive", M),
        reserved(6, 1, M),
        field(7, 1, Bits(&[
            flag(1, "Fill", &[(0, "Interior of primitive is not filled"), (1, "Interior of primitive is filled")]),
            flag(2, "Boundary", &[(0, "Boundary of primitive is not drawn"), (1, "Boundary of primitive is drawn")]),
        ]), "GraFlgs", "Graphics flags", M),
        field(8, 2, Ubin, "Iend", "I-coordinate for primitive end point", M),
        field(10, 2, Ubin, "Bend", "B-coordinate for primitive end point", M),
        field(12, 2, Ubin, "HAXIS", "Length of ellipse X-axis for rounded corner on box", M),
        field(14, 2, Ubin, "VAXIS", "Length of ellipse Y-axis for rounded corner on box", M),
        field(16, 1, Ubin, "MH", "Integer multiplier for radius of full arc", M),
        field(17, 1, Ubin, "MFR", "Fractional multiplier for radius of full arc", M),
        field(18, 2, Code(&[]), "DescID", "Identifies a graphics descriptor", M),
        field(20, 1, Code(&[(0x02, "Overpaint")]), "FGMix", "Foreground mixing rule", O),
        reserved(21, 1, O),
        field(22, 1, Code(&[]), "LineTpe", "Line type for primitive boundary", O),
        field(23, 1, Ubin, "LineWMH", "Line width for primitive boundary: integral multiplier", O),
        field(24, 1, Ubin, "LineWMFR", "Line width for primitive boundary: fractional multiplier", O),
        field(25, 1, Code(&[]), "PattSet", "Pattern set for primitive fill", O),
        field(26, 1, Code(&[]), "PattSymb", "Pattern symbol for primitive fill", O),
        field(27, 2, Sbin, "XMAJ", "I-coordinate of arc major axis end point", O),
        field(29, 2, Sbin, "YMIN", "B-coordinate of arc minor axis end point", O),
        field(31, 2, Sbin, "XMIN", "I-coordinate of arc minor axis end point", O),
        field(33, 2, Sbin, "YMAJ", "B-coordinate of arc major axis end point", O),
    ]),
    // Line Data p. 73.
    triplet(0x7F, &[
        field(2, 4, Code(TEXT_ORIENTATION), "TxtOrent", "Text (I,B) Orientation", M),
        field(6, 2, Ubin, "LeftMar", "Left Margin Offset from page edge", M),
        field(8, 2, Ubin, "TopMar", "Top Margin Offset from page edge", M),
        field(10, 2, Ubin, "RightMar", "Right Margin Offset from page edge", M),
        field(12, 2, Ubin, "BotMar", "Bottom Margin Offset from page edge", M),
    ]),
    // p. 442.
    triplet(0x80, &[
        field(2, 4, Ubin, "SeqNum", "Sequence Number", M),
        field(6, 4, Ubin, "LevNum", "Level Number", M),
    ]),
    // p. 443.
    triplet(0x81, &[
        field(2, 1, Ubin, "PGPRG", "PGP repeating group number", M),
    ]),
    // p. 444.
    triplet(0x82, &[
        reserved(2, 1, M),
        field(3, 1, Code(&[
            (0x00, "Undefined"),
            (0x01, "Unsigned binary number"),
            (0x02, "Signed binary number"),
            (0x03, "Bit string"),
            (0x04, "Defined constant"),
            (0x05, "Character string"),
            (0x06, "Name"),
        ]), "ParmSyn", "Parameter syntax", M),
        rest(4, Undf, "ParmVal", "Parameter value passed", O),
    ]),
    // p. 446.
    triplet(0x83, &[
        field(2, 1, Bits(&[
            flag(0, "Object view control", &[(0, "Intended for viewing"), (1, "Not intended for viewing")]),
            flag(1, "Object indexing control", &[(0, "Intended to be indexed"), (1, "Not intended to be indexed")]),
        ]), "PRSFlg", "Flags that control the presentation of an object", M),
    ]),
    // p. 447.
    triplet(0x84, &[
        field(2, 1, Code(&[(0x01, "Fixed-metric technology"), (0x02, "Relative-metric technology")]), "MetTech", "Metric Technology", M),
        field(3, 1, Code(UNIT_BASE), "RPuBase", "Raster-pattern resolution unit base", M),
        field(4, 2, Ubin, "RPUnits", "Raster-pattern resolution units per unit base", M),
    ]),
    // p. 448.
    repeating(0x85, &[
        field(2, 1, Code(&[
            (0x01, "Corner staple"), (0x02, "Saddle stitch out"), (0x03, "Edge stitch"), (0x04, "Fold in"),
            (0x05, "Separation cut"), (0x06, "Perforation cut"), (0x07, "Z-fold"), (0x08, "Center fold in"),
            (0x09, "Trim after center fold or saddle stitch"), (0x0A, "Punch"), (0x0C, "Perfect bind"), (0x0D, "Ring bind"),
            (0x0E, "C-fold in"), (0x0F, "Accordion fold in"), (0x12, "Saddle stitch in"), (0x14, "Fold out"),
            (0x18, "Center fold out"), (0x19, "Trim"), (0x1E, "C-fold out"), (0x1F, "Accordion fold out"),
            (0x20, "Double parallel fold in"), (0x21, "Double gate fold in"), (0x22, "Single gate fold in"),
            (0x30, "Double parallel fold out"), (0x31, "Double gate fold out"), (0x32, "Single gate fold out"),
        ]), "FOpType", "Finishing operation type", M),
        field(3, 1, Code(&[(0x00, "No finishing option"), (0x01, "Crease")]), "FOpOpt", "Finishing operation option", M),
        reserved(4, 1, M),
        field(5, 1, Code(&[
            (0x00, "Bottom-right corner, bottom edge"),
            (0x01, "Top-right corner, right edge"),
            (0x02, "Top-left corner, top edge"),
            (0x03, "Bottom-left corner, left edge"),
            (0xFF, "Device default reference corner or edge"),
        ]), "RefEdge", "Finishing operation reference corner or edge", M),
        field(6, 1, Ubin, "FOpCnt", "Finishing operation count; 0: use OpPos parameters or device default", M),
        field(7, 2, Ubin, "AxOffst", "Finishing operation axis offset in millimeters; X'FFFF': device default", M),
    ], &FINISHING_POSITIONS),
    // p. 459.
    triplet(0x86, &[
        field(2, 1, Code(&[(0x01, "Stop presentation at point of first text exception and report exception"), (0x02, "Do not stop presentation because of text exceptions")]), "StpTxtEx", "Text exception continuation rule", M),
        reserved(3, 1, M),
        field(4, 1, Code(&[(0x01, "Report text exception"), (0x02, "Do not report text exception")]), "RepTxtEx", "Text exception reporting rule if exception does not stop presentation", M),
        reserved(5, 2, M),
    ]),
    // p. 461.
    triplet(0x87, &[
        field(2, 1, Code(&[(0x01, "Terminate job and hold"), (0x02, "Continue with defaults")]), "StpMedEx", "Media exception continuation rule", M),
        reserved(3, 4, M),
    ]),
    // p. 462.
    triplet(0x88, &[
        field(2, 1, Code(&[(0x01, "Stop presentation at point of first finishing exception and report exception"), (0x02, "Do not stop presentation because of finishing exceptions")]), "StpFinEx", "Finishing exception continuation rule", M),
        reserved(3, 1, M),
        field(4, 1, Code(&[(0x01, "Report finishing exception"), (0x02, "Do not report finishing exception")]), "RepFinEx", "Finishing exception reporting rule if exception does not stop presentation", M),
        reserved(5, 2, M),
    ]),
    // Line Data p. 119.
    triplet(0x89, &[
        reserved(2, 1, M),
        field(3, 1, Bits(&[
            flag(0, "Object name override", &[
                (0, "Do not use selected input data to override object name"),
                (1, "Use selected data to override object name"),
            ]),
        ]), "QualFlg", "Object reference qualifier flags", M),
    ]),
    // Line Data p. 165.
    triplet(0x8A, &[
        reserved(2, 2, M),
        rest(4, Gid, "XMLName", "Name of Start Tag or Attribute in XML data", M),
    ]),
    // p. 464.
    triplet(0x8B, &[
        field(2, 1, Bits(DATA_OBJECT_FONT_FLAGS), "DOFtFlgs", "Flags that specify additional font information", M),
        field(3, 1, Code(&[(0x20, "TrueType/OpenType")]), "FontTech", "Font technology", M),
        field(4, 2, Ubin, "VFS", "Specified vertical font size", M),
        field(6, 2, Ubin, "HFS", "Horizontal scale factor", M),
        field(8, 2, Code(ROTATION), "CharRot", "Clockwise character rotation in degrees", M),
        field(10, 2, Code(&[(0x0003, "Microsoft")]), "EncEnv", "Encoding environment", M),
        field(12, 2, Code(&[(0x0001, "Unicode")]), "EncID", "Environment-specific encoding identifier", M),
        reserved(14, 2, M),
    ]),
    // p. 469.
    triplet(0x8C, &[
        reserved(2, 1, M),
        field(3, 1, Bits(LOCALE_FLAGS), "LocFlgs", "Flags that specify additional syntax information", M),
        field(4, 8, Gid, "LangCode", "Language code as registered in ISO-639; encoding is UTF-16BE", M),
        field(12, 8, Gid, "ScrptCde", "Script code as registered in ISO-15924; encoding is UTF-16BE", M),
        field(20, 8, Gid, "RegCde", "Region code as registered in ISO-3166; encoding is UTF-16BE", M),
        reserved(28, 8, M),
        rest(36, Gid, "VarCde", "Variant code; encoding is UTF-16BE", O),
    ]),
    // p. 472.
    triplet(0x8E, &[
        field(2, 1, Ubin, "Seqnum", "Sequence number", M),
        reserved(3, 1, M),
        rest(4, Undf, "UP3iDat", "Finishing operation data as defined in the UP3i Specification", M),
    ]),
    // p. 473.
    triplet(0x8F, &[
        reserved(2, 2, M),
        field(4, 2, Code(&[(0x0001, "MO:DCA GA")]), "FctSetID", "Specifies the MO:DCA Function Set ID", M),
    ]),
    // p. 474.
    triplet(0x91, &[
        reserved(2, 1, M),
        field(3, 1, Code(&[(0x01, "Process the CMR as an audit CMR"), (0x02, "Process the CMR as an instruction CMR"), (0x03, "Process the CMR as a link CMR")]), "ProcMode", "Specifies the processing mode for the CMR", M),
        field(4, 1, Code(&[
            (0x01, "Data object"),
            (0x02, "Page or overlay"),
            (0x03, "Document"),
            (0x04, "Print file"),
            (0x05, "Page/sheet group"),
        ]), "CMRScpe", "Specifies the scope of the CMR", M),
    ]),
    // Line Data p. 122.
    triplet(0x93, &[
        field(2, 1, Bits(&[
            flag(0, "Start New Symbol if reused", &[(0, "Continue adding to symbol already started"), (1, "Start a new symbol")]),
        ]), "CBCFlgs", "Flags that control the concatenation of bar code data fields", M),
        field(3, 2, Ubin, "SymbID", "Identifies a bar code symbol concatenation", M),
        field(5, 2, Ubin, "SegOrder", "Order of concatenation for this segment; 0: not specified", M),
    ]),
    // p. 476.
    triplet(0x95, &[
        reserved(2, 2, M),
        field(4, 1, Code(RENDERING_INTENT), "IOCARI", "Rendering intent for IOCA objects", M),
        field(5, 1, Code(RENDERING_INTENT), "OCRI", "Rendering intent for container (non-OCA) objects", M),
        field(6, 1, Code(RENDERING_INTENT), "PTOCARI", "Rendering intent for PTOCA texts", M),
        field(7, 1, Code(RENDERING_INTENT), "GOCARI", "Rendering intent for AFP GOCA objects", M),
        reserved(8, 2, M),
    ]),
    // p. 479.
    triplet(0x96, &[
        field(2, 1, Code(&[(0x01, "Stop presentation at point of first CMR tag exception and report exception"), (0x02, "Do not stop presentation because of CMR tag exceptions")]), "StpCMREx", "CMR tag exception continuation rule", M),
        reserved(3, 1, M),
        field(4, 1, Code(&[(0x01, "Report CMR tag exception"), (0x02, "Do not report CMR tag exception")]), "RepCMREx", "CMR tag exception reporting rule if exception does not stop presentation", M),
        reserved(5, 2, M),
    ]),
    // p. 481.
    triplet(0x97, &[
        reserved(2, 1, M),
        field(3, 2, Code(&[(0x0000, "Device default appearance"), (0x0001, "Device default monochrome appearance")]), "DevApp", "Specifies the appearance to be assumed by the device", M),
        reserved(5, 2, M),
    ]),
    // p. 482.
    triplet(0x9A, &[
        reserved(2, 2, M),
        field(4, 1, Code(UNIT_BASE), "XBase", "Unit base for image resolution in the X direction", M),
        field(5, 1, Code(UNIT_BASE), "YBase", "Unit base for image resolution in the Y direction", M),
        field(6, 2, Ubin, "XResol", "Number of image points in X direction per X unit base", M),
        field(8, 2, Ubin, "YResol", "Number of image points in Y direction per Y unit base", M),
    ]),
    // p. 484.
    triplet(0x9C, &[
        reserved(2, 2, M),
        field(4, 1, Code(&[
            (0x01, "MediaBox"),
            (0x02, "CropBox"),
            (0x03, "BleedBox"),
            (0x04, "TrimBox"),
            (0x05, "ArtBox"),
        ]), "PDFSize", "Parameter used to determine the PDF presentation space size", M),
        field(5, 1, Code(UNIT_BASE), "XocBase", "Presentation space size unit base for the width", O),
        field(6, 1, Code(UNIT_BASE), "YocBase", "Presentation space size unit base for the height", O),
        field(7, 2, Ubin, "XocUnits", "Presentation space size units per unit base for the width", O),
        field(9, 2, Ubin, "YocUnits", "Presentation space size units per unit base for the height", O),
        field(11, 3, Ubin, "XpsSize", "Presentation space width", O),
        field(14, 3, Ubin, "YpsSize", "Presentation space height", O),
    ]),
    // p. 486.
    triplet(0x9D, &[
        reserved(2, 2, M),
        field(4, 1, Code(&[(0x01, "Keep group together as a recovery unit")]), "GrpFnct", "Specifies the purpose of the grouping", M),
    ]),
    // p. 487.
    triplet(0x9E, &[
        reserved(2, 2, M),
        rest(4, Gid, "SetupName", "Setup name; encoding is UTF-16BE", M),
    ]),
    // p. 488.
    triplet(0xE0, &[
        reserved(2, 4, M),
        field(6, 1, Code(&[(0x01, "Password-based (PBKDF2 + AES)"), (0x02, "HSM (PKCS11 API + AES)"), (0xFF, "Custom")]), "EncMthd", "Method used to encrypt the object", M),
        rest(7, Undf, "EncInfo", "Method-specific information about the encryption", M),
    ]),
    // p. 495.
    triplet(0xEA, &[
        reserved(2, 2, M),
        field(4, 1, Bits(&[
            flag(0, "Outline", &[(1, "Display an outline of the object area")]),
            flag(1, "Shading", &[(1, "Shade the object area")]),
            flag(2, "Icon", &[(1, "Display a device-specific failure icon in the object area")]),
        ]), "IndFlags", "Flags that specify the failure indications to display", M),
        field(5, 1, Ubin, "AltTxtLen", "Length of the following AltText", M),
        rest(6, Gid, "AltText", "Alternate text string of AltTxtLen bytes in UTF-16BE, then data without architectural definition", O),
    ]),
    // p. 498.
    triplet(0xFF, &[
        reserved(2, 2, M),
        rest(4, Undf, "DatExt", "Data bytes that extend the data field of the previous triplet", M),
    ]),
];
