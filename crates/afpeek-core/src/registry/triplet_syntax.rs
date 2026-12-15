// Transcribed from the syntax tables of MO:DCA 11 ch. 6, at the pages given in
// `triplet_table.rs`. Offsets count from Tlength. Sorted by ID (checked by a test).

use super::syntax::{
    BitDef, FieldType::*, M, O, ROTATION, TripletSyntax, UNIT_BASE, field, flag, reserved, rest,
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
    }
}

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
    // p. 393.
    triplet(0x24, &[
        field(2, 1, Code(&[(0x00, "Usage-dependent"), (0x02, "Page Overlay"), (0x05, "Coded Font")]), "ResType", "Specifies the resource type", M),
        field(3, 1, Code(&[]), "ResLID", "Specifies the resource local ID", M),
    ]),
    // p. 395.
    triplet(0x26, &[
        field(2, 2, Code(ROTATION), "CharRot", "Specifies the clockwise character rotation", M),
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
    // p. 421.
    triplet(0x5D, &[
        field(2, 2, Ubin, "Hscale", "Specifies the horizontal scale factor in 1440ths of an inch (20ths of a point)", M),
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
    // FOCA p. 185.
    triplet(0x6D, &[
        field(2, 2, Code(&[]), "GCSGID", "Graphic Character Set GID", M),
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
];
