// Transcribed from the syntax tables of MO:DCA 11 ch. 5, at the pages given in
// `sf_table.rs`. Sorted by ID (checked by a test).

use super::mmc::MMC_KEYWORDS;
use super::ptoca::STC_COLORS;
use super::syntax::{
    BitDef, Content, FieldDef, FieldType::*, GroupDef, GroupLength, M, O, ROTATION, SfSyntax, Tail,
    UNIT_BASE, field, flag, reserved, rest,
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

/// Data whose last field follows an object content architecture.
const fn object(id: u32, fields: &'static [FieldDef], content: Content) -> SfSyntax {
    let mut s = sf(id, fields, Tail::None);
    s.content = Some(content);
    s
}

/// Begin or End: token name at 0–7, then triplets (MO:DCA p. 34).
const fn named(name: &'static str, meaning: &'static str, mandatory: bool) -> [FieldDef; 1] {
    [field(0, 8, Char, name, meaning, mandatory)]
}

/// One to 254 groups made of a 2-byte RGLength and triplets (MCF, MDR, MPO, MIO).
static TRIPLET_GROUPS: GroupDef = GroupDef {
    length: GroupLength::Leading(2),
    fields: &[field(
        0,
        2,
        Ubin,
        "RGLength",
        "Total length of this repeating group",
        M,
    )],
    triplets: true,
    repeat: None,
};

/// MPS: groups as long as its RGLength field.
static MPS_GROUPS: GroupDef = GroupDef {
    length: GroupLength::Field(0),
    fields: &[
        reserved(0, 4, M),
        field(4, 8, Char, "PsegName", "Name of page segment", M),
    ],
    triplets: false,
    repeat: None,
};

/// LLE: attributes, source and target (p. 239).
static LLE_GROUPS: GroupDef = GroupDef {
    length: GroupLength::Leading(2),
    fields: &[
        field(
            0,
            2,
            Ubin,
            "RGLength",
            "Total length of this repeating group",
            M,
        ),
        field(
            2,
            1,
            Code(&[
                (0x01, "Link attribute specification"),
                (0x02, "Link source specification"),
                (0x03, "Link target specification"),
            ]),
            "RGFunct",
            "Repeating group function",
            M,
        ),
    ],
    triplets: true,
    repeat: None,
};

/// PPO: an object each (p. 343).
static PPO_GROUPS: GroupDef = GroupDef {
    length: GroupLength::Leading(2),
    fields: &[
        field(
            0,
            2,
            Ubin,
            "RGLength",
            "Total length of this repeating group",
            M,
        ),
        field(
            2,
            1,
            Code(&[
                (0x92, "Other object data"),
                (0xDF, "Overlay"),
                (0xFB, "Image (IOCA)"),
            ]),
            "ObjType",
            "Object type",
            M,
        ),
        reserved(3, 2, M),
        field(5, 1, Bits(PPO_FLAGS), "ProcFlgs", "Processing flags", M),
        field(
            6,
            3,
            Sbin,
            "XocaOset",
            "X axis origin for object content; X'FFFFFF': not specified",
            M,
        ),
        field(
            9,
            3,
            Sbin,
            "YocaOset",
            "Y axis origin for object content; X'FFFFFF': not specified",
            M,
        ),
    ],
    triplets: true,
    repeat: None,
};

/// PPO ProcFlgs (p. 344).
static PPO_FLAGS: &[BitDef] = &[
    flag(
        0,
        "0 degrees",
        &[(1, "Preprocess the object at 0 degree orientation")],
    ),
    flag(
        1,
        "90 degrees",
        &[(1, "Preprocess the object at 90 degree orientation")],
    ),
    flag(
        2,
        "180 degrees",
        &[(1, "Preprocess the object at 180 degree orientation")],
    ),
    flag(
        3,
        "270 degrees",
        &[(1, "Preprocess the object at 270 degree orientation")],
    ),
    flag(
        4,
        "Preprocess all objects",
        &[
            (0, "Preprocess only the selected paginated object"),
            (1, "Preprocess all paginated objects in the file"),
        ],
    ),
];

/// IOC (p. 633).
static IM_MAPPING: &[(u32, &str)] = &[
    (0x03E8, "Image point-to-pel"),
    (0x07D0, "Image point-to-two pel (double-dot)"),
];

/// MCC: copy subgroups (p. 246).
static MCC_GROUPS: GroupDef = GroupDef {
    length: GroupLength::Fixed(6),
    fields: &[
        field(0, 2, Ubin, "Startnum", "Starting copy number", M),
        field(2, 2, Ubin, "Stopnum", "Ending copy number", M),
        reserved(4, 1, M),
        field(
            5,
            1,
            Ubin,
            "MMCid",
            "Medium Modification Control identifier; 0: environment default",
            M,
        ),
    ],
    triplets: false,
    repeat: None,
};

/// MSU (p. 311).
static MSU_GROUPS: GroupDef = GroupDef {
    length: GroupLength::Fixed(10),
    fields: &[
        field(0, 8, Char, "SUPname", "Name of text suppression", M),
        reserved(8, 1, M),
        field(9, 1, Ubin, "SUPid", "Text suppression local identifier", M),
    ],
    triplets: false,
    repeat: None,
};

/// MMO (p. 301).
static MMO_GROUPS: GroupDef = GroupDef {
    length: GroupLength::Field(0),
    fields: &[
        field(0, 1, Ubin, "OVLid", "Medium overlay local identifier", M),
        field(
            1,
            1,
            Bits(&[flag(
                0,
                "Raster indicator",
                &[(1, "Raster; retired for the IBM 3800 printer")],
            )]),
            "Flags",
            "Flags",
            M,
        ),
        reserved(2, 2, M),
        field(4, 8, Char, "OVLname", "Name of medium overlay", M),
    ],
    triplets: false,
    repeat: None,
};

/// MCF-1 (p. 625).
static MCF1_GROUPS: GroupDef = GroupDef {
    length: GroupLength::Field(0),
    fields: &[
        field(0, 1, Ubin, "CFLid", "Coded font local ID", M),
        reserved(1, 1, M),
        field(
            2,
            1,
            Code(&[(0x00, "Single-byte coded font")]),
            "Sectid",
            "Coded font section ID; X'41'–X'FE': double-byte coded font",
            M,
        ),
        reserved(3, 1, M),
        field(4, 8, Char, "CFName", "Coded font name", M),
        field(12, 8, Char, "CPName", "Code page name", M),
        field(20, 8, Char, "FCSName", "Font character set name", M),
        field(
            28,
            2,
            Code(ROTATION),
            "CharRot",
            "Character rotation for font",
            O,
        ),
    ],
    triplets: false,
    repeat: None,
};

/// PGP: a group per sheet side or partition (p. 326).
static PGP_GROUPS: GroupDef = GroupDef {
    length: GroupLength::Leading(1),
    fields: &[
        field(0, 1, Ubin, "RGLength", "Length of each repeating group", M),
        field(
            1,
            3,
            Sbin,
            "XmOset",
            "Xm coordinate of page presentation space origin",
            M,
        ),
        field(
            4,
            3,
            Sbin,
            "YmOset",
            "Ym coordinate of page presentation space origin",
            M,
        ),
        field(
            7,
            2,
            Code(ROTATION),
            "PGorient",
            "The page presentation space X-axis rotation from the X axis of the medium presentation space",
            M,
        ),
        field(
            9,
            1,
            Code(PGP_SIDES),
            "SHside",
            "Sheet side and partition selection",
            M,
        ),
        field(
            10,
            1,
            Bits(PGP_FLAGS),
            "PgFlgs",
            "Specify additional presentation controls for the partition",
            O,
        ),
        field(
            11,
            1,
            Ubin,
            "PMCid",
            "Page Modification Control identifier",
            O,
        ),
    ],
    triplets: false,
    repeat: None,
};

static PGP_SIDES: &[(u32, &str)] = &[
    (
        0x00,
        "Page on front side if no N-up, default page placement on front side if N-up",
    ),
    (
        0x01,
        "Page on back side if no N-up, default page placement on back side if N-up",
    ),
    (0x10, "N-up partition 1, front side"),
    (0x11, "N-up partition 1, back side"),
    (0x20, "N-up partition 2, front side"),
    (0x21, "N-up partition 2, back side"),
    (0x30, "N-up partition 3, front side"),
    (0x31, "N-up partition 3, back side"),
    (0x40, "N-up partition 4, front side"),
    (0x41, "N-up partition 4, back side"),
];

/// PgFlgs (p. 330).
static PGP_FLAGS: &[BitDef] = &[
    flag(
        0,
        "Variable page data",
        &[
            (0, "Present variable page data in the partition"),
            (1, "Do not present variable page data in the partition"),
        ],
    ),
    flag(
        1,
        "PMC overlays",
        &[
            (0, "Present PMC overlays in partition"),
            (1, "Do not present PMC overlays in partition"),
        ],
    ),
    flag(
        2,
        "PMC overlay position",
        &[
            (0, "PMC overlay offset from the page origin"),
            (1, "PMC overlay offset from the partition origin"),
        ],
    ),
    flag(
        3,
        "Page view control",
        &[
            (0, "Data intended for viewing"),
            (1, "Data not intended for viewing"),
        ],
    ),
];

static IOB_X_ROTATION: &[(u32, &str)] = &[
    (0x0000, "0 degrees"),
    (0x2D00, "90 degrees"),
    (0x5A00, "180 degrees"),
    (0x8700, "270 degrees"),
    (0xFFFF, "Use the X-axis rotation defined in the object"),
];

static IOB_Y_ROTATION: &[(u32, &str)] = &[
    (0x0000, "0 degrees"),
    (0x2D00, "90 degrees"),
    (0x5A00, "180 degrees"),
    (0x8700, "270 degrees"),
    (0xFFFF, "Use the Y-axis rotation defined in the object"),
];

#[rustfmt::skip]
pub(super) static SF_SYNTAX: &[SfSyntax] = &[
    // MFC, p. 279.
    sf(0xD3A088, &[
        field(0, 1, Bits(&[
            flag(0, "Activate Medium Finishing Control", &[(0, "Process this structured field as a NoOp"), (1, "Process this structured field as specified")]),
        ]), "MFCFlgs", "Medium Finishing Control flags", M),
        reserved(1, 1, M),
        field(2, 1, Code(&[
            (0x00, "No sheet collection processed at the medium map level"),
            (0x01, "Begin medium map level sheet collection"),
            (0x02, "Continue medium map level sheet collection"),
        ]), "MedColl", "Boundary conditions for medium-map level sheet collection", M),
        field(3, 1, Code(&[
            (0x01, "Print file level MFC"),
            (0x02, "Document level MFC, all documents"),
            (0x03, "Document level MFC, selected document"),
            (0x04, "Medium map level MFC, each medium or sheet"),
            (0x05, "Medium map level MFC, collection of media or sheets"),
            (0x06, "Retired value"),
        ]), "MFCScpe", "MFC Scope", M),
    ], Tail::Triplets),
    // TLE, p. 356.
    sf(0xD3A090, &[], Tail::Triplets),
    // MCC, p. 246.
    sf(0xD3A288, &[], Tail::Groups(&MCC_GROUPS)),
    // OBD, p. 313.
    sf(0xD3A66B, &[], Tail::Triplets),
    // IID, p. 631.
    sf(0xD3A67B, &[
        field(0, 12, Code(&[]), "ConData1", "Constant data", M),
        field(12, 1, Code(UNIT_BASE), "XBase", "Unit base for the image X axis", M),
        field(13, 1, Code(UNIT_BASE), "YBase", "Unit base for the image Y axis", M),
        field(14, 2, Ubin, "XUnits", "Image points per unit base for the image X axis", M),
        field(16, 2, Ubin, "YUnits", "Image points per unit base for the image Y axis", M),
        field(18, 2, Ubin, "XSize", "Size of image in X direction", M),
        field(20, 2, Ubin, "YSize", "Size of image in Y direction", M),
        field(22, 6, Code(&[]), "ConData2", "Constant data", M),
        field(28, 2, Ubin, "XCSizeD", "Default size of image cell in X direction", M),
        field(30, 2, Ubin, "YCSizeD", "Default size of image cell in Y direction", M),
        field(32, 2, Code(&[]), "ConData3", "Constant data", M),
        field(34, 2, Code(STC_COLORS), "Color", "Image color", M),
    ], Tail::None),
    // MDD, p. 257. Old MDDs end after YmUnits and should be tolerated (architecture
    // note): what follows is optional here, mandatory in the table.
    sf(0xD3A688, &[
        field(0, 1, Code(UNIT_BASE), "XmBase", "Medium unit base for the X axis", M),
        field(1, 1, Code(UNIT_BASE), "YmBase", "Medium unit base for the Y axis", M),
        field(2, 2, Ubin, "XmUnits", "Medium units per unit base for the X axis", M),
        field(4, 2, Ubin, "YmUnits", "Medium units per unit base for the Y axis", M),
        field(6, 3, Ubin, "XmSize", "Medium extent for the X axis; 0: not specified, X'FFFFFF': presentation process default", O),
        field(9, 3, Ubin, "YmSize", "Medium extent for the Y axis; 0: not specified, X'FFFFFF': presentation process default", O),
        field(12, 1, Bits(&[
            flag(0, "Medium orientation enablement for cut-sheet printers", &[
                (0, "Do not pass the medium orientation to cut-sheet printers"),
                (1, "Pass the medium orientation to cut-sheet printers"),
            ]),
        ]), "MDDFlgs", "Specify control information for the media", O),
    ], Tail::Triplets),
    // CDD, p. 183.
    sf(0xD3A692, &[field(0, 12, Undf, "Retired", "Retired parameters", M)], Tail::Triplets),
    // PTD-1, p. 628.
    sf(0xD3A69B, &[
        field(0, 1, Code(UNIT_BASE), "XptBase", "Text presentation space unit base for the X axis", M),
        field(1, 1, Code(UNIT_BASE), "YptBase", "Text presentation space unit base for the Y axis", M),
        field(2, 2, Ubin, "XptUnits", "Text presentation space units per unit base for the X axis", M),
        field(4, 2, Ubin, "YptUnits", "Text presentation space units per unit base for the Y axis", M),
        field(6, 2, Ubin, "XptSize", "Text presentation space extent for the X axis", M),
        field(8, 2, Ubin, "YptSize", "Text presentation space extent for the Y axis", M),
        reserved(10, 2, O),
    ], Tail::None),
    // PGD, p. 323.
    sf(0xD3A6AF, &[
        field(0, 1, Code(UNIT_BASE), "XpgBase", "Page unit base for the X axis", M),
        field(1, 1, Code(UNIT_BASE), "YpgBase", "Page unit base for the Y axis", M),
        field(2, 2, Ubin, "XpgUnits", "Page units per unit base for the X axis", M),
        field(4, 2, Ubin, "YpgUnits", "Page units per unit base for the Y axis", M),
        field(6, 3, Ubin, "XpgSize", "Page extent for the X axis", M),
        field(9, 3, Ubin, "YpgSize", "Page extent for the Y axis", M),
        reserved(12, 3, M),
    ], Tail::Triplets),
    // GDD, p. 208.
    object(0xD3A6BB, &[rest(0, Undf, "GOCAdes", "Up to 32,759 bytes of GOCA-defined descriptor data", O)], Content::GocaDescriptor),
    // FGD, p. 583.
    sf(0xD3A6C5, &[field(0, 4, Undf, "ConData", "Constant data", M)], Tail::None),
    // BDD, p. 134; BCOCA appendix B, p. 176.
    object(0xD3A6EB, &[rest(0, Undf, "BCOCAdes", "Up to 32,759 bytes of BCOCA-defined descriptor data", O)], Content::BcocaDescriptor),
    // IDD, p. 209.
    object(0xD3A6FB, &[rest(0, Undf, "IOCAdes", "Up to 32,759 bytes of IOCA-defined descriptor data", O)], Content::IocaDescriptor),
    // IOC, p. 633.
    sf(0xD3A77B, &[
        field(0, 3, Ubin, "XoaOset", "X-axis origin of the object area", M),
        field(3, 3, Ubin, "YoaOset", "Y-axis origin of the object area", M),
        field(6, 2, Code(ROTATION), "XoaOrent", "The object area's X-axis rotation from the X axis of the reference coordinate system", M),
        field(8, 2, Code(ROTATION), "YoaOrent", "The object area's Y-axis rotation from the X axis of the reference coordinate system", M),
        field(10, 8, Code(&[]), "ConData1", "Constant data", M),
        field(18, 2, Code(IM_MAPPING), "XMap", "Image mapping in X direction", M),
        field(20, 2, Code(IM_MAPPING), "YMap", "Image mapping in Y direction", M),
        field(22, 2, Code(&[]), "ConData2", "Constant data", M),
    ], Tail::None),
    // MMC, p. 289.
    sf(0xD3A788, &[
        field(0, 1, Ubin, "MMCid", "Medium Modification Control identifier", M),
        field(1, 1, Code(&[(0xFF, "Constant data")]), "Constant", "Constant data", M),
    ], Tail::Keywords(MMC_KEYWORDS)),
    // CTC, p. 582.
    sf(0xD3A79B, &[field(0, 10, Undf, "ConData", "Constant data", M)], Tail::None),
    // PEC, p. 319.
    sf(0xD3A7A8, &[reserved(0, 2, M)], Tail::Triplets),
    // PMC, p. 341.
    sf(0xD3A7AF, &[
        field(0, 1, Ubin, "PMCid", "Page Modification Control identifier", M),
        reserved(1, 1, M),
    ], Tail::Triplets),
    // BPS, p. 167.
    sf(0xD3A85F, &named("PsegName", "Name of the page segment", M), Tail::Triplets),
    // BII, p. 629.
    sf(0xD3A87B, &named("ImoName", "Name of the IM image data object", O), Tail::None),
    // BOC, p. 155.
    sf(0xD3A892, &named("ObjCName", "Name of the object container", M), Tail::Triplets),
    // BPT, p. 169.
    sf(0xD3A89B, &named("PTdoName", "Name of the presentation text data object", O), Tail::Triplets),
    // BPF, p. 161.
    sf(0xD3A8A5, &named("PFName", "Name of the print file", O), Tail::Triplets),
    // BDI, p. 136.
    sf(0xD3A8A7, &named("IndxName", "Name of the document index", O), Tail::Triplets),
    // BDT, p. 138.
    sf(0xD3A8A8, &[
        field(0, 8, Char, "DocName", "Name of the document", M),
        reserved(8, 2, M),
    ], Tail::Triplets),
    // BNG, p. 151.
    sf(0xD3A8AD, &named("PGrpName", "Name of the page group", M), Tail::Triplets),
    // BPG, p. 164.
    sf(0xD3A8AF, &named("PageName", "Name of the page", O), Tail::Triplets),
    // BGR, p. 143.
    sf(0xD3A8BB, &named("GdoName", "Name of the graphics data object", O), Tail::Triplets),
    // BDG, p. 135.
    sf(0xD3A8C4, &named("DEGName", "Name of the document environment group", O), Tail::Triplets),
    // BFG, p. 582.
    sf(0xD3A8C5, &named("FEGName", "Name of the Form Environment Group", O), Tail::None),
    // BRG, p. 172.
    sf(0xD3A8C6, &named("RGrpName", "Name of the resource group", O), Tail::Triplets),
    // BOG, p. 160.
    sf(0xD3A8C7, &named("OEGName", "Name of the object environment group", O), Tail::Triplets),
    // BAG, p. 130.
    sf(0xD3A8C9, &named("AEGName", "Name of the active environment group", O), Tail::Triplets),
    // BMM, p. 147.
    sf(0xD3A8CC, &named("MMName", "Name of the medium map", M), Tail::Triplets),
    // BFM, p. 141.
    sf(0xD3A8CD, &named("FMName", "Name of the form map", O), Tail::Triplets),
    // BRS, p. 174.
    sf(0xD3A8CE, &[
        field(0, 8, Char, "RSName", "Identifier of the resource", M),
        reserved(8, 2, M),
    ], Tail::Triplets),
    // BSG, p. 182.
    sf(0xD3A8D9, &named("REGName", "Name of the resource environment group", O), Tail::Triplets),
    // BMO, p. 149.
    sf(0xD3A8DF, &named("OvlyName", "Name of the overlay", M), Tail::Triplets),
    // BBC, p. 131.
    sf(0xD3A8EB, &named("BCdoName", "Name of the bar code data object", O), Tail::Triplets),
    // BIM, p. 145.
    sf(0xD3A8FB, &named("IdoName", "Name of the image data object", O), Tail::Triplets),
    // EPS, p. 202.
    sf(0xD3A95F, &named("PsegName", "Name of the page segment", O), Tail::None),
    // EII, p. 630.
    sf(0xD3A97B, &named("ImoName", "Name of the IM image data object", O), Tail::None),
    // EOC, p. 198.
    sf(0xD3A992, &named("ObjCName", "Name of the object container", O), Tail::Triplets),
    // EPT, p. 203.
    sf(0xD3A99B, &named("PTdoName", "Name of the presentation text data object", O), Tail::Triplets),
    // EPF, p. 200.
    sf(0xD3A9A5, &named("PFName", "Name of the print file", O), Tail::Triplets),
    // EDI, p. 189.
    sf(0xD3A9A7, &named("IndxName", "Name of the document index", O), Tail::Triplets),
    // EDT, p. 190.
    sf(0xD3A9A8, &named("DocName", "Name of the document", O), Tail::Triplets),
    // ENG, p. 196 (the table says "Name of the overlay", a slip for the page group).
    sf(0xD3A9AD, &named("PGrpName", "Name of the page group", O), Tail::Triplets),
    // EPG, p. 201.
    sf(0xD3A9AF, &named("PageName", "Name of the page", O), Tail::Triplets),
    // EGR, p. 192.
    sf(0xD3A9BB, &named("GdoName", "Name of the graphics data object", O), Tail::Triplets),
    // EDG, p. 188.
    sf(0xD3A9C4, &named("DEGName", "Name of the document environment group", O), Tail::None),
    // EFG, p. 583.
    sf(0xD3A9C5, &named("FEGName", "Name of the Form Environment Group", O), Tail::None),
    // ERG, p. 204.
    sf(0xD3A9C6, &named("RGrpName", "Name of the resource group", O), Tail::Triplets),
    // EOG, p. 199.
    sf(0xD3A9C7, &named("OEGName", "Name of the object environment group", O), Tail::None),
    // EAG, p. 186.
    sf(0xD3A9C9, &named("AEGName", "Name of the active environment group", O), Tail::None),
    // EMM, p. 194.
    sf(0xD3A9CC, &named("MMName", "Name of the medium map", O), Tail::None),
    // EFM, p. 191.
    sf(0xD3A9CD, &named("FMName", "Name of the form map", O), Tail::None),
    // ERS, p. 205.
    sf(0xD3A9CE, &named("RSName", "Name of the resource", O), Tail::None),
    // ESG, p. 206.
    sf(0xD3A9D9, &named("REGName", "Name of the resource environment group", O), Tail::None),
    // EMO, p. 195.
    sf(0xD3A9DF, &named("OvlyName", "Name of the overlay", O), Tail::Triplets),
    // EBC, p. 187.
    sf(0xD3A9EB, &named("BCdoName", "Name of the bar code data object", O), Tail::Triplets),
    // EIM, p. 193.
    sf(0xD3A9FB, &named("IdoName", "Name of the image data object", O), Tail::Triplets),
    // MMT, p. 302 (its table starts the triplets at 8, a slip: RGLength ends at 1).
    sf(0xD3AB88, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // MCF, p. 250.
    sf(0xD3AB8A, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // MCD, p. 248.
    sf(0xD3AB92, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // MPT, p. 310.
    sf(0xD3AB9B, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // MPG, p. 305.
    sf(0xD3ABAF, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // MGO, p. 286.
    sf(0xD3ABBB, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // MDR, p. 259.
    sf(0xD3ABC3, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // IMM, p. 212.
    sf(0xD3ABCC, &named("MMPName", "Name of the medium map to be invoked", M), Tail::Triplets),
    // MMD, p. 299.
    sf(0xD3ABCD, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // MPO, p. 307.
    sf(0xD3ABD8, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // MSU, p. 311.
    sf(0xD3ABEA, &[], Tail::Groups(&MSU_GROUPS)),
    // MBC, p. 245.
    sf(0xD3ABEB, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // MIO, p. 287: one group holding a Mapping Option triplet.
    sf(0xD3ABFB, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // OBP, p. 315: its single repeating group of fixed fields is laid out in place.
    sf(0xD3AC6B, &[
        field(0, 1, Code(&[]), "OAPosID", "The object area position identifier", M),
        field(1, 1, Ubin, "RGLength", "Total length of this repeating group", M),
        field(2, 3, Sbin, "XoaOset", "X-axis origin of the object area", M),
        field(5, 3, Sbin, "YoaOset", "Y-axis origin of the object area", M),
        field(8, 2, Code(ROTATION), "XoaOrent", "The object area's X-axis rotation from the X axis of the reference coordinate system", M),
        field(10, 2, Code(ROTATION), "YoaOrent", "The object area's Y-axis rotation from the X axis of the reference coordinate system", M),
        reserved(12, 1, M),
        field(13, 3, Sbin, "XocaOset", "X-axis origin for object content", M),
        field(16, 3, Sbin, "YocaOset", "Y-axis origin for object content", M),
        field(19, 2, Code(ROTATION), "XocaOrent", "The object content's X-axis rotation from the X axis of the object area coordinate system", M),
        field(21, 2, Code(ROTATION), "YocaOrent", "The object content's Y-axis rotation from the X axis of the object area coordinate system", M),
        field(23, 1, Code(&[
            (0x00, "Page or overlay coordinate system; origin is defined by IPS structured field"),
            (0x01, "Page or overlay coordinate system; standard origin"),
            (0x05, "Retired value"),
        ]), "RefCSys", "Reference coordinate system", M),
    ], Tail::None),
    // ICP, p. 630.
    sf(0xD3AC7B, &[
        field(0, 2, Ubin, "XCOset", "Offset of image cell in X direction", M),
        field(2, 2, Ubin, "YCOset", "Offset of image cell in Y direction", M),
        field(4, 2, Ubin, "XCSize", "Size of image cell in X direction; X'FFFF': default X-extent in IID", M),
        field(6, 2, Ubin, "YCSize", "Size of image cell in Y direction; X'FFFF': default Y-extent in IID", M),
        field(8, 2, Ubin, "XFilSize", "Size of fill rectangle in X direction; X'FFFF': image cell X-extent", M),
        field(10, 2, Ubin, "YFilSize", "Size of fill rectangle in Y direction; X'FFFF': image cell Y-extent", M),
    ], Tail::None),
    // PGP-1, p. 628.
    sf(0xD3ACAF, &[
        field(0, 3, Ubin, "XmOset", "Xm coordinate of page presentation space origin", M),
        field(3, 3, Ubin, "YmOset", "Ym coordinate of page presentation space origin", M),
    ], Tail::None),
    // PPO, p. 343.
    sf(0xD3ADC3, &[], Tail::Groups(&PPO_GROUPS)),
    // IPS, p. 237.
    sf(0xD3AF5F, &[
        field(0, 8, Char, "PsegName", "Name of the page segment resource", M),
        field(8, 3, Sbin, "XpsOset", "X axis origin for positioning objects", M),
        field(11, 3, Sbin, "YpsOset", "Y-axis origin for positioning objects", M),
    ], Tail::Triplets),
    // IPG, p. 232.
    sf(0xD3AFAF, &[
        field(0, 8, Char, "PgName", "Name of the page", M),
        reserved(8, 8, M),
        field(16, 1, Bits(&[
            flag(0, "Format of included page", &[(1, "The referenced page is carried in a document in a print file level resource group")]),
        ]), "IPgFlgs", "Specify control information for the included page", M),
    ], Tail::Triplets),
    // IOB, p. 214.
    sf(0xD3AFC3, &[
        field(0, 8, Char, "ObjName", "Name of the object", M),
        reserved(8, 1, M),
        field(9, 1, Code(&[
            (0x5F, "Page Segment"),
            (0x92, "Other object data"),
            (0x9B, "Presentation Text (PTOCA) with OEG"),
            (0xBB, "Graphics (GOCA)"),
            (0xEB, "Bar Code (BCOCA)"),
            (0xFB, "Image (IOCA)"),
        ]), "ObjType", "Object type", M),
        field(10, 3, Sbin, "XoaOset", "X-axis origin of the object area", M),
        field(13, 3, Sbin, "YoaOset", "Y-axis origin of the object area", M),
        field(16, 2, Code(IOB_X_ROTATION), "XoaOrent", "The object area's X-axis rotation from the X axis of the reference coordinate system, in degrees and minutes", M),
        field(18, 2, Code(IOB_Y_ROTATION), "YoaOrent", "The object area's Y-axis rotation from the X axis of the reference coordinate system, in degrees and minutes", M),
        field(20, 3, Sbin, "XocaOset", "X-axis origin for object content", M),
        field(23, 3, Sbin, "YocaOset", "Y-axis origin for object content", M),
        field(26, 1, Code(&[(0x01, "Page or overlay coordinate system")]), "RefCSys", "Reference coordinate system", M),
    ], Tail::Triplets),
    // IPO, p. 235.
    sf(0xD3AFD8, &[
        field(0, 8, Char, "OvlyName", "Name of the overlay resource", M),
        field(8, 3, Sbin, "XolOset", "X-axis origin for the page overlay", M),
        field(11, 3, Sbin, "YolOset", "Y-axis origin for the page overlay", M),
        field(14, 2, Code(ROTATION), "OvlyOrent", "The overlay's X-axis rotation from the X axis of the including page coordinate system", O),
    ], Tail::Triplets),
    // MPS, p. 309.
    sf(0xD3B15F, &[
        field(0, 1, Ubin, "RGLength", "Length of each repeating group", M),
        reserved(1, 3, M),
    ], Tail::Groups(&MPS_GROUPS)),
    // MCF-1, p. 625.
    sf(0xD3B18A, &[
        field(0, 1, Ubin, "RGLength", "Length of each repeating group", M),
        reserved(1, 3, M),
    ], Tail::Groups(&MCF1_GROUPS)),
    // PTD, p. 354.
    sf(0xD3B19B, &[rest(0, Undf, "PTOCAdes", "Up to 32,759 bytes of PTOCA-defined descriptor data", O)], Tail::None),
    // PGP, p. 326.
    sf(0xD3B1AF, &[
        field(0, 1, Code(&[(0x01, "Reserved constant")]), "Constant", "Reserved constant; must be X'01'", M),
    ], Tail::Groups(&PGP_GROUPS)),
    // MMO, p. 301.
    sf(0xD3B1DF, &[
        field(0, 1, Ubin, "RGLength", "Length of each repeating group", M),
        reserved(1, 3, M),
    ], Tail::Groups(&MMO_GROUPS)),
    // PFC, p. 321.
    sf(0xD3B288, &[
        reserved(0, 1, M),
        field(1, 1, Bits(&[
            flag(0, "Fidelity Control Activation", &[
                (0, "Reset fidelity controls to defaults and apply PFC controls"),
                (1, "Do not reset fidelity controls to defaults before applying PFC controls"),
            ]),
        ]), "PFCFlgs", "Flags", M),
        reserved(2, 2, M),
    ], Tail::Triplets),
    // IEL, p. 210.
    sf(0xD3B2A7, &[], Tail::Triplets),
    // LLE, p. 239.
    sf(0xD3B490, &[
        field(0, 1, Code(&[(0x01, "Navigation link"), (0x02, "Annotation link"), (0x03, "Append link")]), "LnkType", "Link type", M),
        reserved(1, 1, M),
    ], Tail::Groups(&LLE_GROUPS)),
    // IRD, p. 635.
    sf(0xD3EE7B, &[rest(0, Undf, "IMdata", "Up to 32,759 bytes of IM image raster data", O)], Tail::None),
    // OCD, p. 318.
    sf(0xD3EE92, &[rest(0, Undf, "ObjCdat", "Up to 32,759 bytes of object data", O)], Tail::None),
    // PTX, p. 355.
    object(0xD3EE9B, &[rest(0, Undf, "PTOCAdat", "Up to 32,759 bytes of PTOCA-defined data", O)], Content::Ptoca),
    // GAD, p. 207.
    object(0xD3EEBB, &[rest(0, Undf, "GOCAdat", "Up to 32,759 bytes of GOCA-defined data", O)], Content::Goca),
    // BDA, p. 133; BCOCA appendix B, p. 176.
    object(0xD3EEEB, &[rest(0, Undf, "BCOCAdat", "Up to 32,759 bytes of BCOCA-defined data", O)], Content::Bcoca),
    // NOP, p. 312.
    sf(0xD3EEEE, &[rest(0, Undf, "UndfData", "Up to 32,759 bytes of data with no architectural definition", O)], Tail::None),
    // IPD, p. 231.
    object(0xD3EEFB, &[rest(0, Undf, "IOCAdat", "Up to 32,759 bytes of IOCA defined data", O)], Content::Ioca),
];
