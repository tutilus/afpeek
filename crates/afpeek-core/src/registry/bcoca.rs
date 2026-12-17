//! BCOCA data structures (BCOCA Reference ch. 4): the Bar Code Symbol Descriptor
//! carried by the BDD, the Bar Code Symbol Data carried by the BDA (appendix B
//! p. 176), and the special-function parameters of 2D bar codes, which depend on
//! the bar code type and modifier given by the BSD.
//!
//! Offsets are as printed, from the start of the BSD or BSA.

use super::syntax::{FieldDef, FieldType::*, M, O, SequenceDef, field, flag, reserved, rest};
use super::{Spec, SpecDoc};
use crate::registry::syntax::BitDef;

const fn structure(
    code: u16,
    acronym: &'static str,
    name: &'static str,
    page: u16,
    fields: &'static [FieldDef],
) -> SequenceDef {
    SequenceDef {
        code,
        acronym,
        name,
        spec: Spec {
            doc: SpecDoc::Bcoca,
            page,
        },
        fields,
        repeat: None,
    }
}

/// Bar code types, table 9 p. 34.
pub(super) static TYPES: &[(u32, &str)] = &[
    (0x01, "Code 39 (3-of-9 Code), AIM USS-39"),
    (0x02, "MSI (modified Plessey code)"),
    (0x03, "UPC/CGPC—Version A"),
    (0x05, "UPC/CGPC—Version E"),
    (0x06, "UPC—Two-Digit Supplemental (Periodicals)"),
    (0x07, "UPC—Five-Digit Supplemental (Paperbacks)"),
    (0x08, "EAN-8 (includes JAN-short)"),
    (0x09, "EAN-13 (includes JAN-standard)"),
    (0x0A, "Industrial 2-of-5"),
    (0x0B, "Matrix 2-of-5"),
    (0x0C, "Interleaved 2-of-5, ITF-14, AIM USS-I 2/5"),
    (0x0D, "Codabar, 2-of-7, AIM USS-Codabar"),
    (
        0x11,
        "Code 128, GS1-128, UCC/EAN 128, AIM USS-128, Intelligent Mail Container Barcode, Intelligent Mail Package Barcode",
    ),
    (0x16, "EAN Two-Digit Supplemental"),
    (0x17, "EAN Five-Digit Supplemental"),
    (0x18, "POSTNET (deprecated) and PLANET (deprecated)"),
    (0x1A, "RM4SCC and Dutch KIX"),
    (0x1B, "Japan Postal Bar Code"),
    (0x1C, "Data Matrix, GS1 DataMatrix (2D bar code)"),
    (0x1D, "MaxiCode (2D bar code)"),
    (0x1E, "PDF417 (2D bar code)"),
    (0x1F, "Australia Post Bar Code"),
    (0x20, "QR Code, QR Code with Image (2D bar code)"),
    (0x21, "Code 93"),
    (0x22, "Intelligent Mail Barcode"),
    (0x23, "Royal Mail RED TAG (deprecated)"),
    (0x24, "GS1 DataBar"),
    (0x25, "Royal Mail Mailmark"),
    (0x26, "Aztec Code"),
    (0x27, "Han Xin Code"),
];

/// Standard OCA color-value table, table 11 p. 39, and X'FFFF'.
pub(super) static COLORS: &[(u32, &str)] = &[
    (0x0000, "Device default"),
    (0x0001, "Blue"),
    (0x0002, "Red"),
    (0x0003, "Pink/magenta"),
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
    (0xFF00, "Device default"),
    (0xFF01, "Blue"),
    (0xFF02, "Red"),
    (0xFF03, "Pink/magenta"),
    (0xFF04, "Green"),
    (0xFF05, "Turquoise/cyan"),
    (0xFF06, "Yellow"),
    (0xFF07, "Device default"),
    (0xFF08, "Color of medium"),
    (0xFFFF, "Device default color"),
];

/// Bar Code Symbol Descriptor, table 8 p. 31.
#[rustfmt::skip]
pub static BSD: SequenceDef = structure(0, "BSD", "Bar Code Symbol Descriptor", 31, &[
    field(0, 1, Code(&[(0x00, "Ten inches"), (0x01, "Ten centimeters")]), "Unit base", "Unit base", M),
    reserved(1, 1, M),
    field(2, 2, Ubin, "XUPUB", "Units per unit base in the Xbc direction", M),
    field(4, 2, Ubin, "YUPUB", "Units per unit base in the Ybc direction; must be the same as XUPUB", M),
    field(6, 2, Ubin, "X extent", "Width of bar code presentation space in L-units; X'FFFF': default", M),
    field(8, 2, Ubin, "Y extent", "Length of bar code presentation space in L-units; X'FFFF': default", M),
    field(10, 2, Ubin, "Symbol width", "Desired width of symbol in L-units; 0: not specified (use module width)", M),
    field(12, 1, Code(TYPES), "Type", "Bar code type", M),
    field(13, 1, Code(&[]), "Modifier", "Bar code modifier, meaning set by the type (table 10 p. 36)", M),
    field(14, 1, Code(&[(0xFF, "Default")]), "Local ID", "Font local ID for HRI", M),
    field(15, 2, Code(COLORS), "Color", "Color", M),
    field(17, 1, Ubin, "Module width", "Module width in mils; X'FF': default", M),
    field(18, 2, Ubin, "Element height", "Element height in L-units; X'FFFF': default", M),
    field(20, 1, Ubin, "Multiplier", "Height multiplier", M),
    field(21, 2, Ubin, "WE:NE", "Wide-to-narrow ratio; 0: not used by the bar code; X'FFFF': default", M),
]);

/// Bar Code Symbol Data, table 20 p. 94: then special functions for some 2D bar
/// codes, then [`DATA`].
#[rustfmt::skip]
pub static BSA: SequenceDef = structure(0, "BSA", "Bar Code Symbol Data", 94, &[
    field(0, 1, Bits(&[
        flag(0, "HRI", &[(0, "HRI is presented"), (1, "HRI not presented")]),
        BitDef {
            first: 1,
            width: 2,
            name: "Position",
            values: &[(0b00, "Default"), (0b01, "HRI below"), (0b10, "HRI above")],
        },
        flag(3, "SSCAST", &[(0, "Asterisk is not presented"), (1, "Asterisk is presented")]),
        flag(5, "Suppress bar code symbol", &[(0, "Present symbol"), (1, "Suppress symbol")]),
        flag(6, "Suppress blanks", &[(0, "Don't suppress"), (1, "Suppress and adjust")]),
    ]), "Bar code flags", "Attributes specific to this bar code symbol", M),
    field(1, 2, Ubin, "X offset", "Xbc-coordinate of the symbol origin in the bar code presentation space", M),
    field(3, 2, Ubin, "Y offset", "Ybc-coordinate of the symbol origin in the bar code presentation space", M),
]);

/// The symbol's data, after the special functions if any (p. 94).
pub static DATA: FieldDef = rest(
    0,
    Undf,
    "Data",
    "Data to be encoded, in the code page of the bar code type (table 34 p. 149)",
    O,
);

/// Special-function parameters of a bar code type: fixed fields from offset 5,
/// then length-prefixed fields, in order.
#[derive(Debug, PartialEq, Eq)]
pub struct SpecialFunctions {
    pub bar_code: u8,
    /// `None`: any modifier.
    pub modifier: Option<u8>,
    pub def: SequenceDef,
    pub counted: &'static [Counted],
}

/// A length field at offset 0, then `data`, as many bytes as it says.
#[derive(Debug, PartialEq, Eq)]
pub struct Counted {
    pub length: FieldDef,
    pub data: FieldDef,
}

const fn counted(
    size: u16,
    length: &'static str,
    length_meaning: &'static str,
    ty: super::syntax::FieldType,
    data: &'static str,
    data_meaning: &'static str,
) -> Counted {
    Counted {
        length: field(0, size, Ubin, length, length_meaning, M),
        data: rest(size, ty, data, data_meaning, O),
    }
}

const fn special(
    bar_code: u8,
    modifier: Option<u8>,
    name: &'static str,
    page: u16,
    fields: &'static [FieldDef],
    counted: &'static [Counted],
) -> SpecialFunctions {
    SpecialFunctions {
        bar_code,
        modifier,
        def: structure(bar_code as u16, "", name, page, fields),
        counted,
    }
}

const TRANSLATION: BitDef = flag(
    0,
    "EBCDIC",
    &[(0, "Do not translate"), (1, "Convert data to ASCII")],
);
const ESCAPES: BitDef = flag(
    1,
    "Escape sequence handling",
    &[
        (0, "Process escape sequences"),
        (1, "Ignore all escape sequences"),
    ],
);
/// If too much data: use a bigger symbol, or report an exception.
macro_rules! too_much {
    ($bigger:literal) => {
        flag(2, "Too much data", &[(0, $bigger), (1, "Exception exists")])
    };
}
const GS1: BitDef = flag(
    0,
    "GS1 FNC1",
    &[
        (0, "User-defined symbol"),
        (1, "Symbol conforms to GS1 standards"),
    ],
);
const INDUSTRY: BitDef = flag(
    1,
    "Industry FNC1",
    &[
        (0, "User-defined symbol"),
        (1, "Symbol conforms to industry standards"),
    ],
);

const ADDL_PARMS: Counted = counted(
    1,
    "Addl parms length",
    "Length of additional parameter bytes that follow",
    Undf,
    "Addl parms",
    "Reserved; data without current architectural definition",
);

/// QR Code bytes 5–13 (table 31 p. 131), shared with QR Code with Image (table 33).
macro_rules! qr_fields {
    ($($more:expr),* $(,)?) => {
        &[
            field(5, 1, Bits(&[TRANSLATION, ESCAPES, too_much!("Use a bigger QR Code symbol version")]), "Control flags", "How the bar code data is processed", M),
            field(6, 1, Code(&[
                (0x00, "No conversion specified"),
                (0x01, "Code page 500 (International #5)"),
                (0x02, "Code page 290 (Japanese Katakana Ext.)"),
                (0x03, "Code page 1027 (Japanese Latin Extended)"),
                (0x04, "CCSID 1390 to CCSID 943"),
                (0x05, "CCSID 1399 to CCSID 943"),
                (0x06, "CCSID 1390 to CCSID 932"),
                (0x07, "CCSID 1399 to CCSID 932"),
                (0x08, "CCSID 1390 to CCSID 942"),
                (0x09, "CCSID 1399 to CCSID 942"),
            ]), "Conversion", "EBCDIC code page, or SOSI-data conversion, of the data", M),
            field(7, 1, Code(&[(0x00, "Smallest symbol")]), "Version", "Version of symbol (1 to 40)", M),
            field(8, 1, Code(&[
                (0x00, "Level L (7% recovery)"),
                (0x01, "Level M (15% recovery)"),
                (0x02, "Level Q (25% recovery)"),
                (0x03, "Level H (30% recovery)"),
            ]), "Error correction level", "Level of error correction", M),
            field(9, 1, Ubin, "Sequence indicator", "Structured append sequence indicator", M),
            field(10, 1, Ubin, "Total symbols", "Total number of structured-append symbols", M),
            field(11, 1, Ubin, "Parity Data", "Structured append parity data", M),
            field(12, 1, Bits(&[
                flag(0, "UCC/EAN FNC1", &[(0, "User-defined symbol"), (1, "Symbol conforms to UCC/EAN standards")]),
                INDUSTRY,
            ]), "Special-function flags", "Alternate data type identifiers", M),
            field(13, 1, Code(&[]), "Application indicator", "Application indicator for Industry FNC1", M),
            $($more),*
        ]
    };
}

#[rustfmt::skip]
pub(crate) static SPECIAL_FUNCTIONS: &[SpecialFunctions] = &[
    special(0x11, Some(0x06), "Intelligent Mail Package Barcode Special-Function Parameters", 118, &[
        reserved(5, 1, M),
        field(6, 1, Bits(&[
            flag(0, "Banner", &[(0, "Do not suppress the USPS Service Banner"), (1, "Suppress the USPS Service Banner")]),
            flag(1, "IDBars", &[(0, "Do not suppress the Identification Bars"), (1, "Suppress the Identification Bars")]),
        ]), "Intelligent Mail Package Barcode flags", "How the bar code is printed", M),
        reserved(7, 1, M),
    ], &[
        counted(1, "Banner length", "Length of USPS Service Banner string", Undf, "Banner string", "USPS Service Banner string, in UTF-16BE"),
    ]),
    special(0x1C, None, "Data Matrix Special-Function Parameters", 106, &[
        field(5, 1, Bits(&[TRANSLATION, ESCAPES, too_much!("Use a bigger Data Matrix symbol")]), "Control flags", "How the bar code data is processed", M),
        field(6, 2, Ubin, "Desired row size", "Matrix row size; 0: no size specified", M),
        field(8, 2, Ubin, "Desired number of rows", "Number of rows; 0: no size specified", M),
        field(10, 1, Ubin, "Sequence indicator", "Structured append sequence indicator", M),
        field(11, 1, Ubin, "Total symbols", "Total number of structured-append symbols", M),
        field(12, 1, Ubin, "File ID 1st byte", "High-order byte of the structured-append file identification", M),
        field(13, 1, Ubin, "File ID 2nd byte", "Low-order byte of the structured-append file identification", M),
        field(14, 1, Bits(&[
            GS1,
            INDUSTRY,
            flag(2, "Reader programming", &[(0, "Symbol encodes a data symbol"), (1, "Symbol encodes a message used to program the reader system")]),
            BitDef { first: 3, width: 2, name: "Hdr/Trl Macro", values: &[
                (0b00, "No header or trailer"),
                (0b01, "Use the 05 Macro header/trailer"),
                (0b10, "Use the 06 Macro header/trailer"),
                (0b11, "No header or trailer"),
            ] },
            BitDef { first: 5, width: 3, name: "Encodation scheme", values: &[
                (0b000, "Device default – usually Auto encoding"),
                (0b001, "ASCII"),
                (0b010, "C40"),
                (0b011, "Text"),
                (0b100, "X12"),
                (0b101, "EDIFACT"),
                (0b110, "Base 256"),
                (0b111, "Auto encoding"),
            ] },
        ]), "Special-function flags", "Alternate data type, reader programming, macro and encodation", M),
    ], &[]),
    special(0x1D, None, "MaxiCode Special-Function Parameters", 120, &[
        field(5, 1, Bits(&[TRANSLATION, ESCAPES]), "Control flags", "How the bar code data is processed", M),
        field(6, 1, Code(&[(0x02, "Mode 2"), (0x03, "Mode 3"), (0x04, "Mode 4"), (0x05, "Mode 5"), (0x06, "Mode 6")]), "Symbol mode", "Symbol mode", M),
        field(7, 1, Ubin, "Sequence indicator", "Structured append sequence indicator", M),
        field(8, 1, Ubin, "Total symbols", "Total number of structured-append symbols", M),
        field(9, 1, Bits(&[
            flag(0, "Zipper", &[(0, "No zipper pattern"), (1, "Vertical zipper pattern on right")]),
        ]), "Special-function flags", "Zipper pattern", M),
    ], &[]),
    special(0x1E, None, "PDF417 Special-Function Parameters", 125, &[
        field(5, 1, Bits(&[TRANSLATION, ESCAPES]), "Control flags", "How the bar code data is processed", M),
        field(6, 1, Ubin, "Data symbols", "Number of data symbol characters per row", M),
        field(7, 1, Ubin, "Rows", "Desired number of rows; X'FF': minimum necessary rows", M),
        field(8, 1, Ubin, "Security", "Security level", M),
    ], &[
        counted(2, "Macro length", "Length of Macro PDF417 Control Block that follows", Undf, "Macro data", "Data for a Macro PDF417 Control Block"),
    ]),
    special(0x20, Some(0x02), "QR Code Special-Function Parameters", 131, qr_fields!(), &[]),
    special(0x20, Some(0x12), "QR Code with Image Special-Function Parameters", 139, qr_fields!(
        field(14, 1, Bits(&[
            flag(0, "Presentation order", &[(0, "Present QR Code symbol first"), (1, "Present images first")]),
            flag(1, "Present only images", &[(0, "Present both the QR Code symbol and the images"), (1, "Present only the images")]),
        ]), "QR Code with Image special-function flags", "Presentation of the symbol and images", M),
    ), &[
        counted(2, "RepGrps Length", "Total length of all repeating groups that follow", Undf, "Image Information Blocks", "Zero or more Image Information Blocks, each with its length"),
    ]),
    special(0x26, None, "Aztec Code Special-Function Parameters", 100, &[
        field(5, 1, Bits(&[TRANSLATION, ESCAPES, too_much!("Use a bigger Aztec Code symbol")]), "Control flags", "How the bar code data is processed", M),
        reserved(6, 1, M),
        field(7, 1, Code(&[(0xFF, "Smallest symbol")]), "Desired number of layers", "Number of layers (0 to 32)", M),
        field(8, 1, Code(&[(0xFF, "Use default")]), "Error correction level", "Level of error correction (5% to 95%)", M),
        field(9, 1, Bits(&[
            GS1,
            INDUSTRY,
            flag(2, "Reader init", &[(0, "Symbol encodes a data symbol"), (1, "Symbol encodes a reader initialization symbol")]),
        ]), "Special-function flags", "Alternate data type and reader initialization", M),
        field(10, 1, Code(&[]), "Application indicator", "Application indicator for Industry FNC1", M),
        field(11, 1, Ubin, "Sequence indicator", "Structured append sequence indicator", M),
        field(12, 1, Ubin, "Total symbols", "Total number of structured-append symbols", M),
    ], &[
        counted(1, "Append ID length", "Structured append ID length", Char, "Append ID", "Structured append ID"),
        ADDL_PARMS,
    ]),
    special(0x27, None, "Han Xin Code Special-Function Parameters", 114, &[
        field(5, 1, Bits(&[TRANSLATION, ESCAPES, too_much!("Use a bigger Han Xin Code symbol")]), "Control flags", "How the bar code data is processed", M),
        reserved(6, 1, M),
        field(7, 1, Code(&[(0x00, "Smallest symbol")]), "Version", "Version of symbol (1 to 84)", M),
        field(8, 1, Code(&[
            (0x01, "Level 1 (8% recovery)"),
            (0x02, "Level 2 (15% recovery)"),
            (0x03, "Level 3 (23% recovery)"),
            (0x04, "Level 4 (30% recovery)"),
        ]), "Error correction level", "Level of error correction", M),
        field(9, 1, Bits(&[GS1, INDUSTRY]), "Special-function flags", "Alternate data type identifiers", M),
        field(10, 1, Code(&[]), "Application indicator", "Application indicator for Industry FNC1", M),
    ], &[ADDL_PARMS]),
];

/// The special functions of a bar code type and modifier, if it has some.
pub fn special_functions(bar_code: u8, modifier: u8) -> Option<&'static SpecialFunctions> {
    SPECIAL_FUNCTIONS
        .iter()
        .find(|s| s.bar_code == bar_code && s.modifier.is_none_or(|m| m == modifier))
}
