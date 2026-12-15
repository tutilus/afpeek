//! IOCA self-defining fields (IOCA Reference, table 3 p. 22, syntax in ch. 5 and
//! appendix D for those of the IDD).
//!
//! Long format: one-byte code, one-byte length of the parameters, parameters from
//! offset 2. Extended format: X'FE' and a second code byte, two-byte length,
//! parameters from offset 4 (p. 21). Offsets are as printed, from the code.

use super::syntax::{FieldDef, FieldType::*, M, O, SequenceDef, field, flag, reserved, rest};
use super::{Spec, SpecDoc};

/// First byte of an extended-format code.
pub const EXTENDED: u8 = 0xFE;

pub static LONG_HEADER: &[FieldDef] = &[
    field(0, 1, Code(&[]), "ID", "Self-defining field code", M),
    field(
        1,
        1,
        Ubin,
        "LENGTH",
        "Length of the parameters to follow",
        M,
    ),
];

pub static EXTENDED_HEADER: &[FieldDef] = &[
    field(0, 2, Code(&[]), "ID", "Self-defining field code", M),
    field(
        2,
        2,
        Ubin,
        "LENGTH",
        "Length of the parameters to follow",
        M,
    ),
];

/// IDD parameters before its self-defining fields (appendix D, p. 156).
pub static IDD: &[FieldDef] = &[
    field(
        0,
        1,
        Code(&[(0x00, "10 inches"), (0x01, "10 centimeters")]),
        "UNITBASE",
        "Unit base",
        M,
    ),
    field(
        1,
        2,
        Ubin,
        "XRESOL",
        "Horizontal resolution in image points per unit base",
        M,
    ),
    field(
        3,
        2,
        Ubin,
        "YRESOL",
        "Vertical resolution in image points per unit base",
        M,
    ),
    field(
        5,
        2,
        Ubin,
        "XSIZE",
        "Horizontal size of the Image Presentation Space in image points",
        M,
    ),
    field(
        7,
        2,
        Ubin,
        "YSIZE",
        "Vertical size of the Image Presentation Space in image points",
        M,
    ),
];

const fn sdf(code: u16, name: &'static str, page: u16, fields: &'static [FieldDef]) -> SequenceDef {
    SequenceDef {
        code,
        acronym: "",
        name,
        spec: Spec {
            doc: SpecDoc::Ioca,
            page,
        },
        fields,
        repeat: None,
    }
}

static COLOR_SPACES: &[(u32, &str)] = &[
    (0x01, "RGB"),
    (0x04, "CMYK"),
    (0x06, "Highlight color space"),
    (0x08, "CIELAB"),
    (0x40, "Standard OCA color space"),
];

/// Set Bilevel Image Color, p. 158.
static NAMED_COLORS: &[(u32, &str)] = &[
    (0x0000, "Presentation process default"),
    (0x0001, "Blue"),
    (0x0002, "Red"),
    (0x0003, "Magenta or pink"),
    (0x0004, "Green"),
    (0x0005, "Cyan or turquoise"),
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
    (0xFF00, "Presentation process default"),
    (0xFF01, "Blue"),
    (0xFF02, "Red"),
    (0xFF03, "Magenta or pink"),
    (0xFF04, "Green"),
    (0xFF05, "Cyan or turquoise"),
    (0xFF06, "Yellow"),
    (0xFF07, "Presentation process default"),
    (0xFF08, "Color of the medium"),
    (0xFFFF, "Presentation process default"),
];

/// Image Encoding COMPRID, p. 34.
static COMPRESSIONS: &[(u32, &str)] = &[
    (0x00, "(Retired)"),
    (0x01, "IBM MMR-Modified Modified Read"),
    (0x02, "(Retired)"),
    (0x03, "No compression"),
    (0x04, "(Retired)"),
    (0x05, "(Retired)"),
    (0x06, "RL4 (Run Length 4)"),
    (0x07, "(Retired)"),
    (0x08, "ABIC (Bilevel Q-Coder)"),
    (0x09, "TIFF algorithm 2"),
    (0x0A, "Concatenated ABIC"),
    (0x0B, "Color compression used by OS/2 Image Support"),
    (0x0C, "TIFF PackBits"),
    (0x0D, "TIFF LZW"),
    (0x0E, "TIFF LZW with Differencing Predictor"),
    (0x20, "Solid Fill Rectangle"),
    (0x80, "G3 MH-Modified Huffman"),
    (0x81, "G3 MH-Modified READ"),
    (0x82, "G4 MMR-Modified Modified READ"),
    (0x83, "JPEG algorithms"),
    (0x84, "JBIG2"),
    (0xFE, "User-defined algorithms"),
];

/// IDE Structure FORMAT, p. 41; X'8n' is nColor.
static COLOR_MODELS: &[(u32, &str)] = &[
    (0x01, "RGB"),
    (0x02, "YCrCb"),
    (0x04, "CMYK"),
    (0x12, "YCbCr"),
    (0x82, "nColor"),
    (0x83, "nColor"),
    (0x84, "nColor"),
    (0x85, "nColor"),
    (0x86, "nColor"),
    (0x87, "nColor"),
    (0x88, "nColor"),
    (0x89, "nColor"),
    (0x8A, "nColor"),
    (0x8B, "nColor"),
    (0x8C, "nColor"),
    (0x8D, "nColor"),
    (0x8E, "nColor"),
    (0x8F, "nColor"),
];

const fn size(offset: u16, name: &'static str, mandatory: bool) -> FieldDef {
    field(
        offset,
        1,
        Ubin,
        name,
        "Number of bits per IDE for this component",
        mandatory,
    )
}

#[rustfmt::skip]
pub(crate) static SDFS: &[SequenceDef] = &[
    sdf(0x70, "Begin Segment", 25, &[
        field(2, 4, Ubin, "NAME", "Name of the Image Segment", O),
    ]),
    sdf(0x71, "End Segment", 26, &[]),
    sdf(0x8C, "Begin Tile", 55, &[]),
    sdf(0x8D, "End Tile", 56, &[]),
    sdf(0x8E, "Begin Transparency Mask", 70, &[]),
    sdf(0x8F, "End Transparency Mask", 71, &[]),
    sdf(0x91, "Begin Image Content", 28, &[
        field(2, 1, Code(&[(0xFF, "IOCA image object")]), "OBJTYPE", "Object type", M),
    ]),
    sdf(0x93, "End Image Content", 30, &[]),
    sdf(0x94, "Image Size", 32, &[
        field(2, 1, Code(&[
            (0x00, "10 inches"),
            (0x01, "10 centimeters"),
            (0x02, "Logical (resolution ratio)"),
        ]), "UNITBASE", "Unit base", M),
        field(3, 2, Ubin, "HRESOL", "Horizontal resolution", M),
        field(5, 2, Ubin, "VRESOL", "Vertical resolution", M),
        field(7, 2, Ubin, "HSIZE", "Horizontal size in image points", M),
        field(9, 2, Ubin, "VSIZE", "Vertical size in image points", M),
    ]),
    sdf(0x95, "Image Encoding", 34, &[
        field(2, 1, Code(COMPRESSIONS), "COMPRID", "Compression algorithm", M),
        field(3, 1, Code(&[
            (0x00, "(Retired)"),
            (0x01, "RIDIC (Recording Image Data Inline Coding)"),
            (0x03, "Bottom-to-Top"),
            (0x04, "Unpadded RIDIC"),
            (0xFE, "See the External Algorithm Specification"),
        ]), "RECID", "Recording algorithm", M),
        field(4, 1, Code(&[(0x00, "Left-to-right"), (0x01, "Right-to-left")]), "BITORDR", "Bit order within each image data byte", O),
    ]),
    sdf(0x96, "IDE Size", 37, &[
        field(2, 1, Ubin, "IDESZ", "Number of bits in each IDE", M),
    ]),
    // Retired (appendix G).
    sdf(0x97, "Image LUT-ID", 177, &[
        field(2, 1, Code(&[]), "LUTID", "LUT-ID identifier", M),
    ]),
    sdf(0x98, "Band Image", 38, &[
        field(2, 1, Ubin, "BCOUNT", "Number of bands", M),
        rest(3, Undf, "BITCNT", "Bit count for each band, one byte each", M),
    ]),
    sdf(0x9B, "IDE Structure", 41, &[
        field(2, 1, Bits(&[
            flag(0, "ASFLAG", &[(0, "Additive"), (1, "Subtractive")]),
            flag(1, "GRAYCODE", &[(0, "Off"), (1, "On")]),
        ]), "FLAGS", "Additive or subtractive, gray coding", M),
        field(3, 1, Code(COLOR_MODELS), "FORMAT", "Color model", M),
        reserved(4, 3, M),
        size(7, "SIZE1", M),
        size(8, "SIZE2", O),
        size(9, "SIZE3", O),
        size(10, "SIZE4", O),
        size(11, "SIZE5", O),
        size(12, "SIZE6", O),
        size(13, "SIZE7", O),
        size(14, "SIZE8", O),
        size(15, "SIZE9", O),
        size(16, "SIZE10", O),
        size(17, "SIZE11", O),
        size(18, "SIZE12", O),
        size(19, "SIZE13", O),
        size(20, "SIZE14", O),
        size(21, "SIZE15", O),
    ]),
    sdf(0x9F, "External Algorithm Specification", 47, &[
        field(2, 1, Code(&[(0x00, "Recording algorithm"), (0x10, "Compression algorithm")]), "ALGTYPE", "Type of algorithm specified", M),
        reserved(3, 1, M),
        rest(4, Undf, "ALGSPEC", "Recording Algorithm Specification or Compression Algorithm Specification", M),
    ]),
    sdf(0xB5, "Tile Position", 57, &[
        field(2, 4, Ubin, "XOFFSET", "Horizontal offset of the tile origin", M),
        field(6, 4, Ubin, "YOFFSET", "Vertical offset of the tile origin", M),
    ]),
    sdf(0xB6, "Tile Size", 58, &[
        field(2, 4, Ubin, "THSIZE", "Horizontal size in image points", M),
        field(6, 4, Ubin, "TVSIZE", "Vertical size in image points", M),
        field(10, 1, Ubin, "RELRES", "Relative resolution of the tile", O),
    ]),
    sdf(0xB7, "Tile Set Color", 61, &[
        field(2, 1, Code(COLOR_SPACES), "CSPACE", "Color space", M),
        reserved(3, 3, M),
        size(6, "SIZE1", M),
        size(7, "SIZE2", M),
        size(8, "SIZE3", M),
        size(9, "SIZE4", M),
        rest(10, Undf, "Color", "Color specification", M),
    ]),
    // IDD only (appendix D).
    sdf(0xF4, "Set Extended Bilevel Image Color", 160, &[
        reserved(2, 1, M),
        field(3, 1, Code(COLOR_SPACES), "ColSpce", "Color space", M),
        reserved(4, 4, M),
        field(8, 1, Ubin, "ColSize1", "Number of bits in component 1", M),
        field(9, 1, Ubin, "ColSize2", "Number of bits in component 2", M),
        field(10, 1, Ubin, "ColSize3", "Number of bits in component 3", M),
        field(11, 1, Ubin, "ColSize4", "Number of bits in component 4", M),
        rest(12, Undf, "Color", "Color specification", M),
    ]),
    sdf(0xF6, "Set Bilevel Image Color", 158, &[
        field(2, 1, Code(&[(0x00, "Foreground")]), "AREA", "Applicability area", M),
        reserved(3, 1, M),
        field(4, 2, Code(NAMED_COLORS), "NAMECOLR", "Named colors", M),
    ]),
    sdf(0xF7, "IOCA Function Set Identification", 163, &[
        field(2, 1, Code(&[(0x01, "Function Set identifier")]), "CATEGORY", "Function Set category", M),
        field(3, 1, Code(&[
            (0x0A, "Function Set 10"),
            (0x0B, "Function Set 11"),
            (0x0E, "Function Set 14"),
            (0x28, "Function Set 40"),
            (0x2A, "Function Set 42"),
            (0x2D, "Function Set 45"),
            (0x30, "Function Set 48"),
        ]), "FCNSET", "Function Set identifier", M),
    ]),
    // Extended format.
    sdf(0xFE92, "Image Data", 73, &[
        rest(4, Undf, "DATA", "Image Data Elements", M),
    ]),
    sdf(0xFE9C, "Band Image Data", 74, &[
        field(4, 1, Code(&[]), "BANDNUM", "Band number", M),
        reserved(5, 2, M),
        rest(7, Undf, "DATA", "Image Data Elements for the band", O),
    ]),
    sdf(0xFEB3, "nColor Names", 45, &[
        reserved(4, 2, M),
        rest(6, Undf, "Names", "Color names, each with its length", M),
    ]),
    sdf(0xFEB8, "Include Tile", 65, &[
        field(4, 4, Code(&[]), "TIRID", "Tile Resource local identifier", M),
    ]),
    sdf(0xFEBB, "Tile TOC", 66, &[
        reserved(4, 2, M),
        rest(6, Undf, "Entries", "One entry per tile: offsets, sizes, compression, data position", O),
    ]),
    sdf(0xFECE, "Image Subsampling", 51, &[
        rest(4, Undf, "SDF", "Self-defining fields that specify the subsampling", O),
    ]),
];

/// The self-defining field with this code, one or two bytes.
pub fn sdf_def(code: u16) -> Option<&'static SequenceDef> {
    SDFS.binary_search_by_key(&code, |s| s.code)
        .ok()
        .map(|i| &SDFS[i])
}
