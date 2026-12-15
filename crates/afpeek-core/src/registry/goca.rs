//! GOCA drawing orders, Begin Segment and GDD parameters (GOCA for AFP Reference:
//! table 20 p. 200, syntax in ch. 7; GDD in appendix A, Set Current Defaults p. 66).
//!
//! Four order formats (p. 77): fixed 1-byte (X'00'), fixed 2-byte (bit 0 of the
//! code off, bit 4 on), long (code and 1-byte length) and extended (X'FE', a
//! qualifier, 2-byte length). Offsets are as printed, from the code. An extended
//! order's `code` is X'FE' then its qualifier (X'FEDC').

use super::syntax::{
    BitDef, FieldDef, FieldType::*, M, O, Repeat, SequenceDef, field, flag, reserved, rest,
};
use super::{Spec, SpecDoc};

/// First byte of an extended-format order.
pub const EXTENDED: u8 = 0xFE;

/// End Segment, accepted as a No-Op by some printers (p. 81).
const END_SEGMENT: u8 = 0x71;

/// Order format, from its code (p. 77).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Fixed1,
    Fixed2,
    Long,
    Extended,
}

impl Format {
    pub fn of(code: u8) -> Self {
        match code {
            0x00 => Format::Fixed1,
            EXTENDED => Format::Extended,
            // End Segment: fixed 2-byte despite its code (p. 81).
            END_SEGMENT => Format::Fixed2,
            c if c & 0x88 == 0x08 => Format::Fixed2,
            _ => Format::Long,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Format::Fixed1 => "fixed 1-byte",
            Format::Fixed2 => "fixed 2-byte",
            Format::Long => "long",
            Format::Extended => "extended",
        }
    }

    /// Bytes before the operand data.
    pub fn header_len(self) -> u64 {
        match self {
            Format::Fixed1 | Format::Fixed2 => 1,
            Format::Long => 2,
            Format::Extended => 4,
        }
    }

    /// Fields before the operand data. A fixed 2-byte order's operand is its own field.
    pub fn header(self) -> &'static [FieldDef] {
        match self {
            Format::Fixed1 | Format::Fixed2 => CODE_HEADER,
            Format::Long => LONG_HEADER,
            Format::Extended => EXTENDED_HEADER,
        }
    }
}

const CODE: FieldDef = field(0, 1, Code(&[]), "CODE", "Order code", M);

pub static CODE_HEADER: &[FieldDef] = &[CODE];

/// Also the header of Begin Segment and of the GDD's parameters.
pub static LONG_HEADER: &[FieldDef] = &[
    CODE,
    field(1, 1, Ubin, "LENGTH", "Length of following data", M),
];

pub static EXTENDED_HEADER: &[FieldDef] = &[
    field(
        0,
        1,
        Code(&[(0xFE, "Extended format")]),
        "CODE",
        "Extended format order code",
        M,
    ),
    field(1, 1, Code(&[]), "QUALIFIER", "Order qualifier code", M),
    field(2, 2, Ubin, "LENGTH", "Length of following data", M),
];

const fn def(
    code: u16,
    acronym: &'static str,
    name: &'static str,
    page: u16,
    fields: &'static [FieldDef],
    repeat: Option<&'static Repeat>,
) -> SequenceDef {
    SequenceDef {
        code,
        acronym,
        name,
        spec: Spec {
            doc: SpecDoc::Goca,
            page,
        },
        fields,
        repeat,
    }
}

const fn order(
    code: u16,
    acronym: &'static str,
    name: &'static str,
    page: u16,
    fields: &'static [FieldDef],
) -> SequenceDef {
    def(code, acronym, name, page, fields, None)
}

/// Begin Segment command (p. 75): its data, SEGL bytes of orders, follows it.
pub static BEGIN_SEGMENT: SequenceDef = order(
    0x70,
    "BSI",
    "Begin Segment",
    75,
    &[
        field(
            2,
            4,
            Ubin,
            "NAME",
            "Name of segment to be created; ignored",
            M,
        ),
        field(6, 1, Bits(&[]), "FLAG1", "Ignored", M),
        field(
            7,
            1,
            Bits(&[
                flag(0, "CHAIN", &[(0, "Chained"), (1, "Unchained")]),
                BitDef {
                    first: 3,
                    width: 1,
                    name: "PROLOG",
                    values: &[(0, "No Prolog"), (1, "Prolog")],
                },
                BitDef {
                    first: 5,
                    width: 2,
                    name: "APP",
                    values: &[
                        (0b00, "New segment"),
                        (0b01, "Reserved"),
                        (0b10, "Reserved"),
                        (0b11, "Append the data to the existing segment"),
                    ],
                },
            ]),
            "FLAG2",
            "Segment Properties 2",
            M,
        ),
        field(8, 2, Ubin, "SEGL", "Segment data length", M),
        field(
            10,
            4,
            Char,
            "P/SNAME",
            "Predecessor/successor name; ignored",
            M,
        ),
    ],
);

/// APP value of an appended segment (p. 76).
pub const APPEND: u8 = 0b11;

/// Standard color table, table 5 p. 15.
static COLORS: &[(u32, &str)] = &[
    (0x0000, "Drawing default"),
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
    (0xFF00, "Drawing default"),
    (0xFF01, "Blue"),
    (0xFF02, "Red"),
    (0xFF03, "Pink/magenta"),
    (0xFF04, "Green"),
    (0xFF05, "Turquoise/cyan"),
    (0xFF06, "Yellow"),
    (0xFF07, "Presentation-process default"),
    (0xFF08, "Color of medium"),
];

static COLOR_SPACES: &[(u32, &str)] = &[
    (0x01, "RGB"),
    (0x04, "CMYK"),
    (0x06, "Highlight color space"),
    (0x08, "CIELAB"),
    (0x40, "Standard OCA color space"),
];

const fn sbin2(offset: u16, name: &'static str, meaning: &'static str) -> FieldDef {
    field(offset, 2, Sbin, name, meaning, M)
}

const fn ubin1(offset: u16, name: &'static str, meaning: &'static str) -> FieldDef {
    field(offset, 1, Ubin, name, meaning, M)
}

/// Coordinate data (p. 79): an (Xg, Yg) pair of 2-byte SBIN.
const POINT: &[FieldDef] = &[
    sbin2(0, "XPOS", "Xg coordinate"),
    sbin2(2, "YPOS", "Yg coordinate"),
];

/// Points from offset 2, numbered from `first`.
const fn points(first: u16) -> Repeat {
    Repeat {
        offset: 2,
        size: 4,
        first,
        label: "Point",
        fields: POINT,
    }
}

static POINTS_FROM_0: Repeat = points(0);
static POINTS_FROM_1: Repeat = points(1);

/// Offset data (p. 79): an (x, y) pair of 1-byte SBIN.
const OFFSET: &[FieldDef] = &[
    field(0, 1, Sbin, "XOFFS", "Offset in Xg direction", M),
    field(1, 1, Sbin, "YOFFS", "Offset in Yg direction", M),
];

/// Offsets from `offset`.
const fn offsets(offset: u16) -> Repeat {
    Repeat {
        offset,
        size: 2,
        first: 0,
        label: "Offset",
        fields: OFFSET,
    }
}

static GRLINE_OFFSETS: Repeat = offsets(6);
static GCRLINE_OFFSETS: Repeat = offsets(2);

static DASHES: Repeat = Repeat {
    offset: 2,
    size: 4,
    first: 0,
    label: "Dash and move",
    fields: &[
        ubin1(0, "DASHH", "Integer portion of length of dash/dot"),
        ubin1(1, "DASHFR", "Fractional portion of length of dash/dot"),
        ubin1(2, "MOVEH", "Integer portion of length of move"),
        ubin1(3, "MOVEFR", "Fractional portion of length of move"),
    ],
};

static IMAGE_FORMAT: &[(u32, &str)] = &[(
    0x00,
    "Each image point is mapped to a presentation device pel",
)];

/// Gradient color data after the fixed fields: its layout depends on the color
/// space of COLSPEC_S (pp. 112, 122).
const fn gradient_colors(offset: u16) -> FieldDef {
    rest(
        offset,
        Undf,
        "COLORS",
        "COLSPEC_S (13–15 bytes), COLVALUE_E (2–4 bytes), OUTSIDE_S, OUTSIDE_E, then optional color stops (OFFSET, COLVALUE)",
        M,
    )
}

#[rustfmt::skip]
pub(crate) static ORDERS: &[SequenceDef] = &[
    order(0x00, "GNOP1", "No-Operation", 118, &[]),
    order(0x01, "GCOMT", "Comment", 95, &[
        rest(2, Undf, "DATA", "Comment data", O),
    ]),
    order(0x04, "GSGCH", "Segment Characteristics", 129, &[
        field(2, 1, Code(&[]), "CHID", "Identification code for characteristics", M),
        rest(3, Undf, "PARMS", "Parameters of characteristics", O),
    ]),
    order(0x08, "GSPS", "Set Pattern Set", 158, &[
        field(1, 1, Code(&[
            (0x00, "Default pattern set"),
            (0xFE, "Local identifier for the pattern set (not supported in AFP GOCA)"),
            (0xFF, "Default pattern set (not supported in AFP GOCA)"),
        ]), "LCID", "Local identifier for the pattern set; X'01'–X'FD': custom patterns and gradients", M),
    ]),
    order(0x0A, "GSCOL", "Set Color", 142, &[
        field(1, 1, Code(&[
            (0x00, "Drawing default"),
            (0x01, "Blue"),
            (0x02, "Red"),
            (0x03, "Magenta (Pink)"),
            (0x04, "Green"),
            (0x05, "Cyan (Turquoise)"),
            (0x06, "Yellow"),
            (0x07, "Device default"),
            (0x08, "Color of medium"),
        ]), "COL", "Value for color attribute", M),
    ]),
    order(0x0C, "GSMX", "Set Mix", 156, &[
        field(1, 1, Code(&[
            (0x00, "Drawing default"),
            (0x01, "Not supported in AFP GOCA"),
            (0x02, "Overpaint"),
            (0x03, "Not supported in AFP GOCA"),
            (0x04, "Not supported in AFP GOCA"),
            (0x05, "Not supported in AFP GOCA"),
        ]), "MODE", "Mix-mode value", M),
    ]),
    order(0x0D, "GSBMX", "Set Background Mix", 132, &[
        field(1, 1, Code(&[
            (0x00, "Drawing default"),
            (0x01, "Not supported in AFP GOCA"),
            (0x02, "Not supported in AFP GOCA"),
            (0x03, "Not supported in AFP GOCA"),
            (0x04, "Not supported in AFP GOCA"),
            (0x05, "Leave Alone"),
        ]), "MODE", "Mix-mode value", M),
    ]),
    order(0x11, "GSFLW", "Set Fractional Line Width", 147, &[
        ubin1(2, "MH", "Integral multiplier of normal line width"),
        ubin1(3, "MFR", "Fractional multiplier of normal line width"),
    ]),
    order(0x18, "GSLT", "Set Line Type", 150, &[
        field(1, 1, Code(&[
            (0x00, "Drawing default"),
            (0x01, "Dotted line"),
            (0x02, "Short-dashed line"),
            (0x03, "Dash-dot line"),
            (0x04, "Double-dotted line"),
            (0x05, "Long-dashed line"),
            (0x06, "Dash-double-dot line"),
            (0x07, "Solid line"),
            (0x08, "Invisible line"),
        ]), "LINETYPE", "Value for line type attribute", M),
    ]),
    order(0x19, "GSLW", "Set Line Width", 151, &[
        field(1, 1, Ubin, "MH", "Integral multiplier of normal line width; 0: drawing default", M),
    ]),
    order(0x1A, "GSLE", "Set Line End", 148, &[
        field(1, 1, Code(&[
            (0x00, "Drawing default"),
            (0x01, "Flat"),
            (0x02, "Square"),
            (0x03, "Round"),
        ]), "LINEEND", "Value for line end attribute", M),
    ]),
    order(0x1B, "GSLJ", "Set Line Join", 149, &[
        field(1, 1, Code(&[
            (0x00, "Drawing default"),
            (0x01, "Bevel"),
            (0x02, "Round"),
            (0x03, "Miter"),
        ]), "LINEJOIN", "Value for line join attribute", M),
    ]),
    def(0x20, "GSCLT", "Set Custom Line Type", 144, &[], Some(&DASHES)),
    order(0x21, "GSCP", "Set Current Position", 143, &[
        sbin2(2, "XPOS", "Xg coordinate of point"),
        sbin2(4, "YPOS", "Yg coordinate of point"),
    ]),
    order(0x22, "GSAP", "Set Arc Parameters", 130, &[
        sbin2(2, "P", "P parameter of arc transform"),
        sbin2(4, "Q", "Q parameter of arc transform"),
        sbin2(6, "R", "R parameter of arc transform"),
        sbin2(8, "S", "S parameter of arc transform"),
    ]),
    order(0x26, "GSECOL", "Set Extended Color", 146, &[
        field(2, 2, Code(COLORS), "COLOR", "Value for color attribute", M),
    ]),
    order(0x28, "GSPT", "Set Pattern Symbol", 159, &[
        field(1, 1, Code(&[
            (0x00, "Drawing default"),
            (0x01, "Dotted pattern 1 (densest)"),
            (0x02, "Dotted pattern 2"),
            (0x03, "Dotted pattern 3"),
            (0x04, "Dotted pattern 4"),
            (0x05, "Dotted pattern 5"),
            (0x06, "Dotted pattern 6"),
            (0x07, "Dotted pattern 7"),
            (0x08, "Dotted pattern 8 (least dense)"),
            (0x09, "Vertical lines"),
            (0x0A, "Horizontal lines"),
            (0x0B, "Diagonal lines 1 (bottom-left to top-right)"),
            (0x0C, "Diagonal lines 2 (bottom-left to top-right)"),
            (0x0D, "Diagonal lines 1 (top-left to bottom-right)"),
            (0x0E, "Diagonal lines 2 (top-left to bottom-right)"),
            (0x0F, "No fill"),
            (0x10, "Solid fill"),
            (0x40, "Blank (No fill)"),
        ]), "PATT", "Pattern symbol; meanings for the default pattern set, a custom pattern or gradient otherwise", M),
    ]),
    order(0x29, "GSMT", "Set Marker Symbol", 155, &[
        field(1, 1, Code(&[
            (0x00, "Drawing default"),
            (0x01, "Cross"),
            (0x02, "Plus"),
            (0x03, "Diamond"),
            (0x04, "Square"),
            (0x05, "6-point star"),
            (0x06, "8-point star"),
            (0x07, "Filled diamond"),
            (0x08, "Filled square"),
            (0x09, "Dot"),
            (0x0A, "Small circle"),
            (0x40, "Blank"),
        ]), "MCPT", "Marker symbol code point, in the default marker set", M),
    ]),
    order(0x33, "GSCC", "Set Character Cell", 134, &[
        sbin2(2, "CELLWI", "Width of character cell, integer part"),
        sbin2(4, "CELLHI", "Height of character cell, integer part"),
        field(6, 2, Ubin, "CELLWFR", "Width of character cell, fractional part", O),
        field(8, 2, Ubin, "CELLHFR", "Height of character cell, fractional part", O),
    ]),
    order(0x34, "GSCA", "Set Character Angle", 133, &[
        sbin2(2, "XPOS", "Xg coordinate of point"),
        sbin2(4, "YPOS", "Yg coordinate of point"),
    ]),
    order(0x35, "GSCH", "Set Character Shear", 141, &[
        sbin2(2, "HX", "Dividend of shear ratio"),
        sbin2(4, "HY", "Divisor of shear ratio"),
    ]),
    order(0x37, "GSMC", "Set Marker Cell", 152, &[
        sbin2(2, "CELLWI", "Width of marker cell"),
        sbin2(4, "CELLHI", "Height of marker cell"),
        field(6, 2, Bits(&[
            flag(0, "NOTDEFLT", &[(0, "Zero means drawing default"), (1, "Zero means a size of zero")]),
        ]), "FLAGS", "Internal flags", O),
    ]),
    order(0x38, "GSCS", "Set Character Set", 140, &[
        field(1, 1, Code(&[
            (0x00, "Drawing default"),
            (0xFF, "Special character set"),
        ]), "LCID", "Local identifier for the character set", M),
    ]),
    order(0x39, "GSCR", "Set Character Precision", 138, &[
        field(1, 1, Code(&[
            (0x00, "Drawing default"),
            (0x01, "String precision"),
            (0x02, "Character precision"),
            (0x03, "Stroke precision (not supported in AFP GOCA)"),
        ]), "PREC", "Value for character precision attribute", M),
    ]),
    order(0x3A, "GSCD", "Set Character Direction", 136, &[
        field(1, 1, Code(&[
            (0x00, "Drawing default"),
            (0x01, "Left to right"),
            (0x02, "Top to bottom"),
            (0x03, "Right to left"),
            (0x04, "Bottom to top"),
        ]), "DIRECTION", "Value for character direction", M),
    ]),
    // Obsolete (appendix C).
    order(0x3B, "GSMP", "Set Marker Precision", 196, &[
        field(1, 1, Code(&[
            (0x00, "Drawing default"),
            (0x01, "String precision"),
            (0x02, "Character precision"),
            (0x03, "Stroke precision (not supported in AFP GOCA)"),
        ]), "PREC", "Value for marker precision attribute", M),
    ]),
    order(0x3C, "GSMS", "Set Marker Set", 154, &[
        field(1, 1, Code(&[
            (0x00, "Default marker set"),
            (0xFF, "Default marker set (not supported in AFP GOCA)"),
        ]), "LCID", "Local identifier for the marker set", M),
    ]),
    order(0x3E, "GEPROL", "End Prolog", 104, &[reserved(1, 1, M)]),
    // Not part of AFP GOCA; accepted as a No-Op by some printers (p. 81).
    order(0x43, "GSPIK", "Set Pick Identifier", 81, &[]),
    order(0x5E, "GECP", "End Custom Pattern", 102, &[reserved(1, 1, M)]),
    order(0x60, "GEAR", "End Area", 101, &[rest(2, Reserved, "DATA", "Reserved; should be zero", O)]),
    order(0x68, "GBAR", "Begin Area", 82, &[
        field(1, 1, Bits(&[
            flag(0, "RES1", &[(1, "Reserved for migration")]),
            flag(1, "BOUNDARY", &[(0, "Do not draw boundary lines"), (1, "Draw boundary lines")]),
            flag(2, "INSIDE", &[(0, "Alternate mode"), (1, "Nonzero Winding mode")]),
        ]), "FLAGS", "Internal flags", M),
    ]),
    // Not part of AFP GOCA; accepted as a No-Op by some printers (p. 81).
    order(0x71, "", "End Segment", 81, &[reserved(1, 1, M)]),
    order(0x80, "GCBOX", "Box at Current Position", 90, &[
        field(2, 2, Reserved, "RES", "Reserved; X'2000' only valid value", M),
        sbin2(4, "XPOS1", "Xg coordinate of diagonal corner"),
        sbin2(6, "YPOS1", "Yg coordinate of diagonal corner"),
        field(8, 2, Ubin, "HAXIS", "Full length of x-direction axis of ellipse for rounded corner", O),
        field(10, 2, Ubin, "VAXIS", "Full length of y-direction axis of ellipse for rounded corner", O),
    ]),
    def(0x81, "GCLINE", "Line at Current Position", 110, &[], Some(&POINTS_FROM_1)),
    def(0x82, "GCMRK", "Marker at Current Position", 116, &[], Some(&POINTS_FROM_1)),
    order(0x83, "GCCHST", "Character String at Current Position", 92, &[
        rest(2, Char, "CP", "Code points of each character in the string", O),
    ]),
    def(0x85, "GCFLT", "Fillet at Current Position", 105, &[], Some(&POINTS_FROM_1)),
    order(0x87, "GCFARC", "Full Arc at Current Position", 107, &[
        ubin1(2, "MH", "Integer portion of multiplier"),
        ubin1(3, "MFR", "Fractional portion of multiplier"),
    ]),
    order(0x91, "GCBIMG", "Begin Image at Current Position", 87, &[
        field(2, 1, Code(IMAGE_FORMAT), "FORMAT", "Format of the image data", M),
        reserved(3, 1, M),
        field(4, 2, Ubin, "WIDTH", "Width of the image data, in image points", M),
        field(6, 2, Ubin, "HEIGHT", "Height of the image data, in rows, or scan lines", M),
    ]),
    order(0x92, "GIMD", "Image Data", 109, &[
        rest(2, Undf, "DATA", "Image data", O),
    ]),
    order(0x93, "GEIMG", "End Image", 103, &[rest(2, Reserved, "DATA", "Reserved; should be zero", O)]),
    order(0xA0, "GSPRP", "Set Pattern Reference Point", 157, &[
        field(2, 1, Bits(&[
            flag(0, "DEFAULT", &[(0, "Set to the specified value"), (1, "Set to the drawing default")]),
        ]), "FLAGS", "Internal flags", M),
        reserved(3, 1, M),
        sbin2(4, "XPOS", "Xg coordinate of the pattern reference point"),
        sbin2(6, "YPOS", "Yg coordinate of the pattern reference point"),
    ]),
    def(0xA1, "GCRLINE", "Relative Line at Current Position", 127, &[], Some(&GCRLINE_OFFSETS)),
    order(0xA3, "GCPARC", "Partial Arc at Current Position", 119, &[
        sbin2(2, "XCENT", "Xg coordinate of the center of the arc"),
        sbin2(4, "YCENT", "Yg coordinate of the center of the arc"),
        ubin1(6, "MH", "Integer portion of multiplier"),
        ubin1(7, "MFR", "Fractional portion of multiplier"),
        field(8, 4, Sbin, "START", "Start angle of arc, modulo 360", M),
        field(12, 4, Sbin, "SWEEP", "Sweep angle of arc, modulo 360", M),
    ]),
    def(0xA5, "GCCBEZ", "Cubic Bezier Curve at Current Position", 97, &[], Some(&POINTS_FROM_1)),
    order(0xB2, "GSPCOL", "Set Process Color", 161, &[
        reserved(2, 1, M),
        field(3, 1, Code(COLOR_SPACES), "COLSPCE", "Color space", M),
        reserved(4, 4, M),
        ubin1(8, "COLSIZE1", "Number of bits in component 1"),
        ubin1(9, "COLSIZE2", "Number of bits in component 2"),
        ubin1(10, "COLSIZE3", "Number of bits in component 3"),
        ubin1(11, "COLSIZE4", "Number of bits in component 4"),
        rest(12, Undf, "COLVALUE", "Color specification", M),
    ]),
    order(0xC0, "GBOX", "Box at Given Position", 90, &[
        field(2, 2, Reserved, "RES", "Reserved; X'2000' only valid value", M),
        sbin2(4, "XPOS0", "Xg coordinate of first corner"),
        sbin2(6, "YPOS0", "Yg coordinate of first corner"),
        sbin2(8, "XPOS1", "Xg coordinate of diagonal corner"),
        sbin2(10, "YPOS1", "Yg coordinate of diagonal corner"),
        field(12, 2, Ubin, "HAXIS", "Full length of x-direction axis of ellipse for rounded corner", O),
        field(14, 2, Ubin, "VAXIS", "Full length of y-direction axis of ellipse for rounded corner", O),
    ]),
    def(0xC1, "GLINE", "Line at Given Position", 110, &[], Some(&POINTS_FROM_0)),
    def(0xC2, "GMRK", "Marker at Given Position", 116, &[], Some(&POINTS_FROM_0)),
    order(0xC3, "GCHST", "Character String at Given Position", 92, &[
        sbin2(2, "XPOS", "Xg coordinate of character string origin"),
        sbin2(4, "YPOS", "Yg coordinate of character string origin"),
        rest(6, Char, "CP", "Code points of each character in the string", O),
    ]),
    def(0xC5, "GFLT", "Fillet at Given Position", 105, &[], Some(&POINTS_FROM_0)),
    order(0xC7, "GFARC", "Full Arc at Given Position", 107, &[
        sbin2(2, "XPOS", "Xg coordinate of the center of the circle or ellipse"),
        sbin2(4, "YPOS", "Yg coordinate of the center of the circle or ellipse"),
        ubin1(6, "MH", "Integer portion of multiplier"),
        ubin1(7, "MFR", "Fractional portion of multiplier"),
    ]),
    order(0xD1, "GBIMG", "Begin Image at Given Position", 87, &[
        sbin2(2, "XPOS", "Xg coordinate of image origin"),
        sbin2(4, "YPOS", "Yg coordinate of image origin"),
        field(6, 1, Code(IMAGE_FORMAT), "FORMAT", "Format of the image data", M),
        reserved(7, 1, M),
        field(8, 2, Ubin, "WIDTH", "Width of the image data, in image points", M),
        field(10, 2, Ubin, "HEIGHT", "Height of the image data, in rows, or scan lines", M),
    ]),
    order(0xDE, "GBCP", "Begin Custom Pattern", 84, &[
        reserved(2, 2, M),
        field(4, 1, Bits(&[
            flag(0, "FULLCOLOR", &[(0, "Bilevel custom pattern"), (1, "Full-color custom pattern")]),
        ]), "FLAGS", "Custom Pattern flags", M),
        field(5, 1, Code(&[]), "PATTSET", "Pattern set of the custom pattern", M),
        field(6, 1, Code(&[]), "PATTSYM", "Pattern symbol of the custom pattern", M),
        sbin2(7, "XLWIND", "Xg coordinate for left edge of the pattern window"),
        sbin2(9, "XRWIND", "Xg coordinate for right edge of the pattern window"),
        sbin2(11, "YBWIND", "Yg coordinate for bottom edge of the pattern window"),
        sbin2(13, "YTWIND", "Yg coordinate for top edge of the pattern window"),
    ]),
    order(0xDF, "GDPT", "Delete Pattern", 99, &[
        reserved(2, 2, M),
        field(4, 1, Code(&[]), "PATTSET", "Pattern set of the pattern(s) to be deleted", M),
        field(5, 1, Code(&[]), "PATTSYM", "Pattern symbol of the pattern to be deleted", O),
    ]),
    def(0xE1, "GRLINE", "Relative Line at Given Position", 127, &[
        sbin2(2, "XPOS0", "Xg coordinate of line start point"),
        sbin2(4, "YPOS0", "Yg coordinate of line start point"),
    ], Some(&GRLINE_OFFSETS)),
    order(0xE3, "GPARC", "Partial Arc at Given Position", 119, &[
        sbin2(2, "XPOS", "Xg coordinate of line start point"),
        sbin2(4, "YPOS", "Yg coordinate of line start point"),
        sbin2(6, "XCENT", "Xg coordinate of the center of the arc"),
        sbin2(8, "YCENT", "Yg coordinate of the center of the arc"),
        ubin1(10, "MH", "Integer portion of multiplier"),
        ubin1(11, "MFR", "Fractional portion of multiplier"),
        field(12, 4, Sbin, "START", "Start angle of arc, modulo 360", M),
        field(16, 4, Sbin, "SWEEP", "Sweep angle of arc, modulo 360", M),
    ]),
    def(0xE5, "GCBEZ", "Cubic Bezier Curve at Given Position", 96, &[], Some(&POINTS_FROM_0)),
    order(0xFEDC, "GLGD", "Linear Gradient", 112, &[
        reserved(4, 2, M),
        field(6, 1, Code(&[]), "PATTSET", "Pattern set of the gradient", M),
        field(7, 1, Code(&[]), "PATTSYM", "Pattern symbol of the gradient", M),
        sbin2(8, "X_S", "Xg coordinate of the start of the gradient line"),
        sbin2(10, "Y_S", "Yg coordinate of the start of the gradient line"),
        sbin2(12, "X_E", "Xg coordinate of the end of the gradient line"),
        sbin2(14, "Y_E", "Yg coordinate of the end of the gradient line"),
        gradient_colors(16),
    ]),
    order(0xFEDD, "GRGD", "Radial Gradient", 122, &[
        reserved(4, 2, M),
        field(6, 1, Code(&[]), "PATTSET", "Pattern set of the gradient", M),
        field(7, 1, Code(&[]), "PATTSYM", "Pattern symbol of the gradient", M),
        sbin2(8, "XPOS_S", "Xg coordinate of the center of the start full arc"),
        sbin2(10, "YPOS_S", "Yg coordinate of the center of the start full arc"),
        ubin1(12, "MH_S", "Integer portion of the multiplier for the start full arc"),
        ubin1(13, "MFR_S", "Fractional portion of the multiplier for the start full arc"),
        sbin2(14, "XPOS_E", "Xg coordinate of the center of the end full arc"),
        sbin2(16, "YPOS_E", "Yg coordinate of the center of the end full arc"),
        ubin1(18, "MH_E", "Integer portion of the multiplier for the end full arc"),
        ubin1(19, "MFR_E", "Fractional portion of the multiplier for the end full arc"),
        gradient_colors(20),
    ]),
];

/// The order with this code: one byte, or X'FE' then the qualifier.
pub fn order_def(code: u16) -> Option<&'static SequenceDef> {
    ORDERS
        .binary_search_by_key(&code, |o| o.code)
        .ok()
        .map(|i| &ORDERS[i])
}

/// GDD self-identifying parameters, long format (appendix A p. 181, appendix C p. 197).
#[rustfmt::skip]
pub(crate) static GDD_PARAMETERS: &[SequenceDef] = &[
    order(0x21, "SCD", "Set Current Defaults", 66, &[
        field(2, 1, Code(&[
            (0x00, "Drawing attributes"),
            (0x01, "Line attributes"),
            (0x02, "Character attributes"),
            (0x03, "Marker attributes"),
            (0x04, "Pattern attributes"),
            (0x0B, "Arc parameters"),
            (0x10, "Process color attributes"),
            (0x11, "Normal line width attribute"),
        ]), "SET", "Attribute set", M),
        field(3, 2, Bits(&[]), "MASK", "Set mask: one bit per item of the attribute set (pp. 67–69)", M),
        field(5, 1, Bits(&[
            flag(0, "DEFAULT", &[
                (0, "Set the indicated items to their standard default values"),
                (1, "Set the indicated items to the values in DATA"),
            ]),
        ]), "FLAGS", "Flags", M),
        rest(6, Undf, "DATA", "Default values of the items set in MASK, in mask bit order", O),
    ]),
    order(0xF6, "", "Window Specification", 182, &[
        field(2, 1, Bits(&[
            flag(0, "PPS", &[(0, "2-D")]),
            flag(1, "ABS", &[(1, "Absolute; picture is designed for presentation in L-units")]),
            flag(3, "IMGRES", &[
                (0, "Resolution not defined or non-symmetric image"),
                (1, "X and Y resolutions are equal and defined by IMXYRES"),
            ]),
            flag(4, "IMGNS", &[
                (0, "Resolution not defined or symmetric image"),
                (1, "Image resolution is 120 × 144 points per inch"),
            ]),
        ]), "FLAGS", "Picture presentation space, dimensions and image resolution", M),
        reserved(3, 1, M),
        field(4, 1, Code(&[(0x00, "16-bit high-byte-first signed integer")]), "CFORMAT", "Geometric parameter format", M),
        field(5, 1, Code(&[(0x00, "Ten inches"), (0x01, "Ten centimeters")]), "UBASE", "Unit base for GPS", M),
        field(6, 2, Ubin, "XRESOL", "Number of Xg units per unit base", M),
        field(8, 2, Ubin, "YRESOL", "Number of Yg units per unit base", M),
        field(10, 2, Ubin, "IMXYRES", "Number of image points per unit base in X and Y; 0: not specified", M),
        sbin2(12, "XLWIND", "Xg coordinate for left edge of GPS window"),
        sbin2(14, "XRWIND", "Xg coordinate for right edge of GPS window"),
        sbin2(16, "YBWIND", "Yg coordinate for bottom edge of GPS window"),
        sbin2(18, "YTWIND", "Yg coordinate for top edge of GPS window"),
        // Allowed for migration (p. 183, note 1).
        field(20, 4, Reserved, "RES", "Reserved; allowed for migration only", O),
    ]),
    // Retired (appendix C).
    order(0xF7, "", "Drawing Order Subset", 197, &[
        field(2, 1, Code(&[(0xB0, "Drawing order subset")]), "SUBSET", "Drawing order subset", M),
        reserved(3, 2, M),
        field(5, 1, Code(&[(0x02, "Drawing order subset level 2.0")]), "SUBLEV", "Drawing order subset level", M),
        field(6, 1, Code(&[(0x00, "Version 0")]), "VERSION", "Version", M),
        field(7, 1, Ubin, "LENGTH", "Length of following field", M),
        field(8, 1, Code(&[(0x00, "16-bit high-byte-first signed integer")]), "GEOM", "Coordinate formats in data", M),
    ]),
];

pub fn gdd_parameter(code: u8) -> Option<&'static SequenceDef> {
    GDD_PARAMETERS
        .binary_search_by_key(&u16::from(code), |p| p.code)
        .ok()
        .map(|i| &GDD_PARAMETERS[i])
}
