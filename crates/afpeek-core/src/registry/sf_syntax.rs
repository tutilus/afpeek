// Transcribed from the syntax tables of MO:DCA 11 ch. 5, at the pages given in
// `sf_table.rs`. Sorted by ID (checked by a test).

use super::syntax::{
    Content, FieldDef, FieldType::*, GroupDef, GroupLength, M, O, ROTATION, SfSyntax, Tail,
    UNIT_BASE, field, reserved, rest,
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
    // TLE, p. 356.
    sf(0xD3A090, &[], Tail::Triplets),
    // OBD, p. 313.
    sf(0xD3A66B, &[], Tail::Triplets),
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
    // BDD, p. 134; BCOCA appendix B, p. 176.
    object(0xD3A6EB, &[rest(0, Undf, "BCOCAdes", "Up to 32,759 bytes of BCOCA-defined descriptor data", O)], Content::BcocaDescriptor),
    // IDD, p. 209.
    object(0xD3A6FB, &[rest(0, Undf, "IOCAdes", "Up to 32,759 bytes of IOCA-defined descriptor data", O)], Content::IocaDescriptor),
    // BPS, p. 167.
    sf(0xD3A85F, &named("PsegName", "Name of the page segment", M), Tail::Triplets),
    // BOC, p. 155.
    sf(0xD3A892, &named("ObjCName", "Name of the object container", M), Tail::Triplets),
    // BPT, p. 169.
    sf(0xD3A89B, &named("PTdoName", "Name of the presentation text data object", O), Tail::Triplets),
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
    // BRG, p. 172.
    sf(0xD3A8C6, &named("RGrpName", "Name of the resource group", O), Tail::Triplets),
    // BOG, p. 160.
    sf(0xD3A8C7, &named("OEGName", "Name of the object environment group", O), Tail::Triplets),
    // BAG, p. 130.
    sf(0xD3A8C9, &named("AEGName", "Name of the active environment group", O), Tail::Triplets),
    // BRS, p. 174.
    sf(0xD3A8CE, &[
        field(0, 8, Char, "RSName", "Identifier of the resource", M),
        reserved(8, 2, M),
    ], Tail::Triplets),
    // BBC, p. 131.
    sf(0xD3A8EB, &named("BCdoName", "Name of the bar code data object", O), Tail::Triplets),
    // BIM, p. 145.
    sf(0xD3A8FB, &named("IdoName", "Name of the image data object", O), Tail::Triplets),
    // EPS, p. 202.
    sf(0xD3A95F, &named("PsegName", "Name of the page segment", O), Tail::None),
    // EOC, p. 198.
    sf(0xD3A992, &named("ObjCName", "Name of the object container", O), Tail::Triplets),
    // EPT, p. 203.
    sf(0xD3A99B, &named("PTdoName", "Name of the presentation text data object", O), Tail::Triplets),
    // EDT, p. 190.
    sf(0xD3A9A8, &named("DocName", "Name of the document", O), Tail::Triplets),
    // ENG, p. 196 (the table says "Name of the overlay", a slip for the page group).
    sf(0xD3A9AD, &named("PGrpName", "Name of the page group", O), Tail::Triplets),
    // EPG, p. 201.
    sf(0xD3A9AF, &named("PageName", "Name of the page", O), Tail::Triplets),
    // EGR, p. 192.
    sf(0xD3A9BB, &named("GdoName", "Name of the graphics data object", O), Tail::Triplets),
    // ERG, p. 204.
    sf(0xD3A9C6, &named("RGrpName", "Name of the resource group", O), Tail::Triplets),
    // EOG, p. 199.
    sf(0xD3A9C7, &named("OEGName", "Name of the object environment group", O), Tail::None),
    // EAG, p. 186.
    sf(0xD3A9C9, &named("AEGName", "Name of the active environment group", O), Tail::None),
    // ERS, p. 205.
    sf(0xD3A9CE, &named("RSName", "Name of the resource", O), Tail::None),
    // EBC, p. 187.
    sf(0xD3A9EB, &named("BCdoName", "Name of the bar code data object", O), Tail::Triplets),
    // EIM, p. 193.
    sf(0xD3A9FB, &named("IdoName", "Name of the image data object", O), Tail::Triplets),
    // MCF, p. 250.
    sf(0xD3AB8A, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // MDR, p. 259.
    sf(0xD3ABC3, &[], Tail::Groups(&TRIPLET_GROUPS)),
    // IMM, p. 212.
    sf(0xD3ABCC, &named("MMPName", "Name of the medium map to be invoked", M), Tail::Triplets),
    // MPO, p. 307.
    sf(0xD3ABD8, &[], Tail::Groups(&TRIPLET_GROUPS)),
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
    // IPS, p. 237.
    sf(0xD3AF5F, &[
        field(0, 8, Char, "PsegName", "Name of the page segment resource", M),
        field(8, 3, Sbin, "XpsOset", "X axis origin for positioning objects", M),
        field(11, 3, Sbin, "YpsOset", "Y-axis origin for positioning objects", M),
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
    // PTD, p. 354.
    sf(0xD3B19B, &[rest(0, Undf, "PTOCAdes", "Up to 32,759 bytes of PTOCA-defined descriptor data", O)], Tail::None),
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
