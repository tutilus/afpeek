//! Structured fields of Page Definitions (Line Data Reference ch. 5), in a table
//! searched after the MO:DCA one.

use super::ptoca::STC_COLORS;
use super::syntax::{
    BitDef, FieldDef, FieldType::*, GroupDef, GroupLength, M, O, SfSyntax, Tail, field, flag,
    reserved, rest,
};
use crate::introducer::SfId;

const fn sf(id: u32, fields: &'static [FieldDef], tail: Tail) -> SfSyntax {
    let [_, a, b, c] = id.to_be_bytes();
    SfSyntax {
        id: SfId([a, b, c]),
        fields,
        tail,
        content: None,
    }
}

const fn named(name: &'static str, meaning: &'static str, mandatory: bool) -> [FieldDef; 1] {
    [field(0, 8, Char, name, meaning, mandatory)]
}

/// Flag whose name says what it does when set.
macro_rules! on {
    ($bit:expr, $name:literal) => {
        flag($bit, $name, &[(1, $name)])
    };
}

/// Text (I,B) orientation.
pub(super) static TEXT_ORIENTATION: &[(u32, &str)] = &[
    (0x0000_2D00, "0, 90 degrees"),
    (0x2D00_5A00, "90, 180 degrees"),
    (0x5A00_8700, "180, 270 degrees"),
    (0x8700_0000, "270, 360 degrees"),
];

static DEFAULT_FONT: &[(u32, &str)] = &[(0xFF, "Presentation system default font")];
static NOT_SPECIFIED: &[(u32, &str)] = &[(0x00, "Not specified")];
static ALIGNMENT: &[(u32, &str)] = &[(0x00, "Left aligned"), (0x01, "Right aligned")];

#[rustfmt::skip]
static LND_FLAGS: &[BitDef] = &[
    on!(0, "End Page if Skipping"),
    on!(1, "End Page if Spacing"),
    on!(2, "Generate Inline Position"),
    on!(3, "Generate Baseline Position"),
    on!(4, "Generate Font Change"),
    on!(5, "Generate Suppression"),
    on!(6, "Reuse Record"),
    on!(7, "Use Fixed Data"),
    on!(9, "Use Compatibility TRC"),
    on!(10, "Set Text Color"),
    on!(11, "Conditional Processing"),
    on!(12, "Resource Object Include"),
    on!(13, "Relative Baseline Position"),
];

#[rustfmt::skip]
static RCD_FLAGS: &[BitDef] = &[
    on!(2, "Generate Inline Position"),
    on!(3, "Generate Baseline Position"),
    on!(4, "Generate Font Change"),
    on!(5, "Generate Suppression"),
    on!(6, "Field RCD"),
    on!(7, "Use Fixed Data"),
    on!(11, "Conditional Processing RCD"),
    on!(13, "Relative Baseline Position"),
    on!(16, "New Page"),
    on!(17, "Print Page Number"),
    on!(18, "Reset Page Number"),
    on!(19, "Group Indicator"),
    flag(20, "Field Delimiter Size", &[(0, "1-byte field delimiter"), (1, "2-byte field delimiter")]),
    on!(21, "Use Record ID"),
];

#[rustfmt::skip]
static XMD_FLAGS: &[BitDef] = &[
    on!(2, "Generate Inline Position"),
    on!(3, "Generate Baseline Position"),
    on!(4, "Generate Font Change"),
    on!(5, "Generate Suppression"),
    on!(6, "Field XMD"),
    on!(7, "Use Fixed Data"),
    on!(10, "Attribute XMD"),
    on!(11, "Conditional Processing XMD"),
    on!(12, "Relative Inline Position"),
    on!(13, "Relative Baseline Position"),
    on!(16, "New Page"),
    on!(17, "Print Page Number"),
    on!(18, "Reset Page Number"),
    on!(19, "Group Indicator"),
    flag(20, "Field Delimiter Size", &[(0, "1-byte field delimiter"), (1, "2-byte field delimiter")]),
    on!(21, "Use Start Tag"),
    on!(23, "Header/Trailer Continued"),
];

/// CCP (table 13, p. 79): as long as its RGLgth.
#[rustfmt::skip]
static CCP_GROUPS: GroupDef = GroupDef {
    length: GroupLength::Field(8),
    fields: &[
        field(0, 1, Code(&[
            (0, "Immediately before presenting current line (default)"),
            (1, "Immediately before presenting current line"),
            (2, "Before presenting current subpage"),
            (129, "Immediately after presenting current line"),
            (130, "After presenting current subpage"),
        ]), "Timing of Action", "When the action is to be taken", M),
        field(1, 1, Code(&[
            (0, "Ignore"),
            (1, "Continue using current medium map with page eject"),
            (2, "Invoke named Medium Map"),
            (3, "Invoke first Medium Map"),
            (4, "Invoke next Medium Map"),
        ]), "Medium Map Action", "Action to be taken for the Medium Map", M),
        field(2, 8, Char, "Medium Map Name", "Medium Map invoked by action 2", M),
        field(10, 1, Code(&[
            (0, "Ignore"),
            (1, "Continue using current Data Map with page eject"),
            (2, "Invoke named Data Map"),
            (3, "Invoke first Data Map"),
            (4, "Invoke next Data Map"),
        ]), "Data Map Action", "Action to be taken for the Data Map", M),
        field(11, 8, Char, "Data Map Name", "Data Map invoked by action 2", M),
        field(19, 1, Code(&[
            (0, "Any change"),
            (1, "Equal to"),
            (2, "Less than"),
            (3, "Equal to or less than"),
            (4, "Greater than"),
            (5, "Equal to or greater than"),
            (6, "Not equal"),
            (7, "Take the action without comparison"),
        ]), "Comparison", "Comparison between the input data and the comparison string", M),
        rest(20, Gid, "Comparison String", "Text compared with the input data, in its encoding", M),
    ],
    triplets: false,
    repeat: None,
};

#[rustfmt::skip]
pub(super) static LINE_DATA_SYNTAX: &[SfSyntax] = &[
    // RCD, p. 124.
    sf(0xD3A68D, &[
        field(0, 10, Gid, "RecID", "Record descriptor ID", M),
        field(10, 1, Code(&[
            (0x00, "Body RCD"),
            (0x01, "Page Header RCD"),
            (0x02, "Page Trailer RCD"),
            (0x03, "Group Header RCD"),
        ]), "RecType", "Record Type", M),
        field(11, 3, Bits(RCD_FLAGS), "RCDFlgs", "Record descriptor flags", M),
        reserved(14, 1, M),
        field(15, 2, Ubin, "IPos", "Inline Position", M),
        field(17, 2, Sbin, "BPos", "Absolute baseline position, or relative if RCDFlgs bit 13 is set", M),
        field(19, 4, Code(TEXT_ORIENTATION), "TxtOrent", "Text (I,B) Orientation", M),
        field(23, 1, Code(DEFAULT_FONT), "FntLID", "Primary font local ID", M),
        field(24, 2, Ubin, "FLDrcd", "Field RCD Pointer", M),
        field(26, 8, Char, "SupName", "Suppression token name", M),
        field(34, 1, Code(NOT_SPECIFIED), "SOLid", "Shift-out font local ID", M),
        field(35, 4, Ubin, "DataStrt", "Data start position", M),
        field(39, 2, Ubin, "DataLgth", "Data length; X'FFFF': place remaining bytes", M),
        field(41, 2, Ubin, "CONDrcd", "Conditional Processing RCD Pointer", M),
        field(43, 1, Code(&[]), "SubpgID", "Subpage ID (always X'00' for RCDs)", M),
        field(44, 2, Code(&[]), "CCPID", "CCP Identifier", M),
        field(46, 2, Ubin, "Pgno", "Starting page number; 0: not specified", M),
        field(48, 2, Ubin, "ESpac", "End Space", M),
        field(50, 1, Code(ALIGNMENT), "Align", "Field Alignment", M),
        field(51, 2, Code(&[]), "FldDelim", "Field Delimiter", M),
        field(53, 2, Ubin, "Fldno", "Field Number; 0: not specified", M),
        field(55, 2, Ubin, "AdBIncr", "Additional baseline increment", M),
        reserved(57, 13, M),
    ], Tail::Triplets),
    // XMD, p. 151.
    sf(0xD3A68E, &[
        field(0, 1, Code(&[
            (0x00, "Body Element"),
            (0x01, "Page Header Element"),
            (0x02, "Page Trailer Element"),
            (0x03, "Group Header Element"),
        ]), "ElmType", "Element Type", M),
        field(1, 3, Bits(XMD_FLAGS), "XMDFlgs", "XML descriptor flags", M),
        reserved(4, 1, M),
        field(5, 2, Sbin, "IPos", "Absolute inline position, or relative if XMDFlgs bit 12 is set", M),
        field(7, 2, Sbin, "BPos", "Baseline position, relative if XMDFlgs bit 13 is set", M),
        field(9, 4, Code(TEXT_ORIENTATION), "TxtOrent", "Text (I,B) Orientation", M),
        field(13, 1, Code(DEFAULT_FONT), "FntLID", "Primary font local ID", M),
        field(14, 2, Ubin, "FLDxmd", "Field XMD Pointer", M),
        reserved(16, 2, M),
        field(18, 8, Char, "SupName", "Suppression token name", M),
        reserved(26, 1, M),
        field(27, 4, Ubin, "DataStrt", "Data start position", M),
        field(31, 2, Ubin, "DataLgth", "Data length; X'FFFF': place remaining bytes", M),
        field(33, 2, Ubin, "CONDxmd", "Conditional Processing XMD Pointer", M),
        field(35, 1, Code(&[]), "SubpgID", "Subpage ID (always X'00' for XMDs)", M),
        field(36, 2, Code(&[]), "CCPID", "CCP Identifier", M),
        field(38, 2, Ubin, "Pgno", "Starting page number; 0: not specified", M),
        field(40, 2, Ubin, "ESpac", "End Space", M),
        field(42, 1, Code(ALIGNMENT), "Align", "Field Alignment", M),
        field(43, 2, Code(&[]), "FldDelim", "Field Delimiter", M),
        field(45, 2, Ubin, "Fldno", "Field Number; 0: not specified", M),
        field(47, 2, Ubin, "AdBIncr", "Additional baseline increment", M),
        reserved(49, 13, M),
    ], Tail::Triplets),
    // DXD, p. 82.
    sf(0xD3A6E3, &[field(0, 4, Undf, "ConData", "Constant data", M)], Tail::None),
    // LND, p. 98. Old LNDs end after DataLgth (architecture note, p. 99): what
    // follows is optional here, mandatory in the table.
    sf(0xD3A6E7, &[
        field(0, 2, Bits(LND_FLAGS), "LNDFlgs", "Line descriptor flags", M),
        field(2, 2, Ubin, "IPos", "Inline Position", M),
        field(4, 2, Sbin, "BPos", "Absolute baseline position, or relative if LNDFlgs bit 13 is set", M),
        field(6, 4, Code(TEXT_ORIENTATION), "TxtOrent", "Text (I,B) Orientation", M),
        field(10, 1, Code(DEFAULT_FONT), "FntLID", "Primary font local ID", M),
        field(11, 1, Code(&[(0x00, "No channel code")]), "ChnlCde", "Channel code", M),
        field(12, 2, Ubin, "NLNDskp", "Next LND if skipping", M),
        field(14, 2, Ubin, "NLNDsp", "Next LND if spacing", M),
        field(16, 2, Ubin, "NLNDreu", "Next LND if reusing data", M),
        field(18, 8, Char, "SupName", "Suppression token name", M),
        field(26, 1, Code(NOT_SPECIFIED), "SOLid", "Shift-out font local ID", M),
        field(27, 4, Ubin, "DataStrt", "Data start position", M),
        field(31, 2, Ubin, "DataLgth", "Data length; X'FFFF': place remaining bytes", M),
        field(33, 2, Code(STC_COLORS), "TxtColor", "Text color value", O),
        field(35, 2, Ubin, "NLNDccp", "Next LND if conditional processing", O),
        field(37, 1, Code(&[]), "SubpgID", "Subpage ID", O),
        field(38, 2, Code(&[]), "CCPID", "CCP Identifier", O),
    ], Tail::Triplets),
    // CCP, p. 78.
    sf(0xD3A7CA, &[
        field(0, 2, Code(&[]), "CCPid", "CCP Identifier", M),
        field(2, 2, Code(&[(0x0000, "Last or only CCP")]), "NxtCCPid", "Next CCP Identifier", M),
        field(4, 1, Bits(&[
            flag(0, "Before subpage actions", &[(1, "Action before a subpage boundary")]),
            flag(1, "After subpage actions", &[(1, "Action after a subpage boundary")]),
            flag(2, "Spacing actions", &[
                (0, "Space according to the ANSI carriage control value"),
                (1, "Suppress spacing; print only"),
            ]),
        ]), "CCPFlgs", "Conditional Processing Flags", M),
        reserved(5, 1, M),
        field(6, 2, Ubin, "NumRGs", "Number of repeating groups", M),
        field(8, 2, Ubin, "RGLgth", "Length of each repeating group", M),
        field(10, 2, Ubin, "CSLgth", "Length of comparison string", M),
    ], Tail::Groups(&CCP_GROUPS)),
    // BDM, p. 69.
    sf(0xD3A8CA, &[
        field(0, 8, Char, "DMName", "Name of the Data Map", M),
        field(8, 1, Code(&[
            (0x00, "Traditional line data using LNDs"),
            (0x01, "Line data containing record format IDs using RCDs"),
            (0x02, "XML data containing start and end tags using XMDs"),
        ]), "DatFmt", "Data formatting specified by this Data Map", O),
    ], Tail::Triplets),
    // BPM, p. 77.
    sf(0xD3A8CB, &named("PMName", "Name of the Page Map", O), Tail::None),
    // BDX, p. 76.
    sf(0xD3A8E3, &named("DMXName", "Name of the Data Map Transmission Subcase", O), Tail::None),
    // EDM, p. 83.
    sf(0xD3A9CA, &named("DMName", "Name of the Data Map", O), Tail::None),
    // EPM, p. 85.
    sf(0xD3A9CB, &named("PMName", "Name of the Page Map", O), Tail::None),
    // EDX, p. 84.
    sf(0xD3A9E3, &named("DMXName", "Name of the Data Map Transmission Subcase", O), Tail::None),
    // LNC, p. 97.
    sf(0xD3AAE7, &[field(0, 2, Ubin, "NumDSC", "Number of LND, RCD, or XMD structured fields in the Data Map Transmission Subcase", M)], Tail::None),
    // FDS, p. 86.
    sf(0xD3AAEC, &[field(0, 2, Ubin, "TxtLgth", "Number of data bytes in following FDX structured fields", M)], Tail::None),
    // IDM, p. 88.
    sf(0xD3ABCA, &named("DMName", "Name of the new Data Map in the Page Definition", M), Tail::None),
    // FDX, p. 87.
    sf(0xD3EEEC, &[rest(0, Gid, "Text", "Fixed text to be added", O)], Tail::None),
];
