//! Syntax descriptions mirroring the references' syntax tables
//! (Offset, Type, Name, Range, Meaning, M/O columns).

use super::{Spec, SpecDoc};
use crate::introducer::SfId;

/// Where the introducer and its extension are defined (MO:DCA table 6).
pub const INTRODUCER_SPEC: Spec = Spec {
    doc: SpecDoc::Modca,
    page: 20,
};

/// Where padding is defined (MO:DCA ch. 3).
pub const PADDING_SPEC: Spec = Spec {
    doc: SpecDoc::Modca,
    page: 24,
};

/// One row of a syntax table. Offsets are relative to the structured field data,
/// the triplet start (Tlength at 0) or the repeating group start.
#[derive(Debug, PartialEq, Eq)]
pub struct FieldDef {
    pub offset: u16,
    pub len: Len,
    pub name: &'static str,
    pub ty: FieldType,
    pub meaning: &'static str,
    pub mandatory: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Len {
    Fixed(u16),
    /// Up to the end of the enclosing area (`n` in the references).
    Rest,
}

/// Data types (MO:DCA "How to Read the Syntax Diagrams", p. v).
#[derive(Debug, PartialEq, Eq)]
pub enum FieldType {
    /// Character string, EBCDIC unless a X'01' triplet says otherwise.
    Char,
    Ubin,
    Sbin,
    Undf,
    /// Row with no type: "Reserved; should be zero".
    Reserved,
    /// Code with its documented values.
    Code(&'static [(u32, &'static str)]),
    Bits(&'static [BitDef]),
    /// FQN global identifier: CHAR, OID or US-ASCII URL depending on the
    /// preceding FQNFmt (MO:DCA p. 371).
    Gid,
}

impl FieldDef {
    /// Offsets as printed in the references: `0–7`, `9`, `4–n`.
    pub fn offsets(&self) -> String {
        match self.len {
            Len::Fixed(1) => self.offset.to_string(),
            Len::Fixed(n) => format!("{}–{}", self.offset, self.offset + n - 1),
            Len::Rest => format!("{}–n", self.offset),
        }
    }
}

impl FieldType {
    /// Type column of the references; empty for reserved rows.
    pub fn name(&self) -> &'static str {
        match self {
            FieldType::Char => "CHAR",
            FieldType::Ubin => "UBIN",
            FieldType::Sbin => "SBIN",
            FieldType::Undf => "UNDF",
            FieldType::Reserved => "",
            FieldType::Code(_) => "CODE",
            FieldType::Bits(_) => "BITS",
            FieldType::Gid => "CHAR/OID/URL",
        }
    }
}

/// Bits `first..first + width` of a BITS field, bit 0 being the most significant.
#[derive(Debug, PartialEq, Eq)]
pub struct BitDef {
    pub first: u8,
    pub width: u8,
    pub name: &'static str,
    pub values: &'static [(u32, &'static str)],
}

/// What follows the fixed fields of a structured field.
#[derive(Debug, PartialEq, Eq)]
pub enum Tail {
    None,
    Triplets,
    Groups(&'static GroupDef),
    /// Groups whose format is set by an earlier structured field of the resource.
    Controlled(&'static Controlled),
    /// Two-byte keywords, a code and its parameter, described by the one whose
    /// `code` it is (MMC).
    Keywords(&'static [SequenceDef]),
}

/// Repeating group (MO:DCA ch. 3, p. 28).
#[derive(Debug, PartialEq, Eq)]
pub struct GroupDef {
    pub length: GroupLength,
    pub fields: &'static [FieldDef],
    /// Triplets follow the group's fields, up to the group's end.
    pub triplets: bool,
    /// Fields repeated after `fields` up to the group's end.
    pub repeat: Option<&'static Repeat>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupLength {
    /// RGLength in the group's first bytes, counting itself.
    Leading(u8),
    /// Every group has the length given by the fixed field at this offset.
    Field(u16),
    Fixed(u16),
    /// A count byte at this offset, then `unit` bytes per count: the group is
    /// `at + 1 + unit × count` bytes.
    Counted {
        at: u16,
        unit: u16,
    },
    /// The value of the control field of a [`Controlled`] tail.
    Control,
}

/// Repeating groups set by a byte of an earlier structured field of the same
/// resource, such as the FOCA CFI group length in the CFC (FOCA ch. 6).
#[derive(Debug, PartialEq, Eq)]
pub struct Controlled {
    pub control: SfId,
    pub offset: u16,
    /// Value assumed when the control field is not found: the one the reference
    /// requires or gives as default.
    pub default: u8,
    /// Group format for a control value; `None` matches any value.
    pub formats: &'static [(Option<u8>, &'static GroupDef)],
}

impl Controlled {
    pub fn format(&self, value: u8) -> Option<&'static GroupDef> {
        self.formats
            .iter()
            .find(|(v, _)| v.is_none_or(|v| v == value))
            .map(|&(_, g)| g)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct SfSyntax {
    pub id: SfId,
    pub fields: &'static [FieldDef],
    pub tail: Tail,
    /// Grammar of the last field, an object's data.
    pub content: Option<Content>,
}

/// Object content architectures with a decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content {
    /// Presentation text: control sequences and code points.
    Ptoca,
    /// Image Segment, possibly split over consecutive IPDs.
    Ioca,
    /// IDD: Image Presentation Space, then self-defining fields.
    IocaDescriptor,
    /// GOCA segments, possibly split over consecutive GADs.
    Goca,
    /// GDD: self-identifying parameters.
    GocaDescriptor,
    /// BDA: Bar Code Symbol Data, read with the object's BDD.
    Bcoca,
    /// BDD: Bar Code Symbol Descriptor, then triplets.
    BcocaDescriptor,
}

/// A self-identifying unit of object data: a PTOCA control sequence, an IOCA
/// self-defining field… Its `fields` include its header, at the references' offsets.
#[derive(Debug, PartialEq, Eq)]
pub struct SequenceDef {
    /// PTOCA: function type with its low-order bit cleared. IOCA and GOCA: the
    /// code, two bytes for the extended format (X'FE92').
    pub code: u16,
    /// Empty where the reference gives none.
    pub acronym: &'static str,
    pub name: &'static str,
    pub spec: Spec,
    pub fields: &'static [FieldDef],
    /// Fields repeated after `fields` up to the unit's end, such as GOCA points.
    pub repeat: Option<&'static Repeat>,
}

/// Fields repeated from `offset` to the end of a unit, `size` bytes each, offsets
/// relative to each repetition. Repetitions are numbered from `first`, as in the
/// references (XPOS0, XPOS1…).
#[derive(Debug, PartialEq, Eq)]
pub struct Repeat {
    pub offset: u16,
    pub size: u16,
    pub first: u16,
    pub label: &'static str,
    pub fields: &'static [FieldDef],
}

/// Triplet fields after Tlength and Tid, which every triplet shares.
#[derive(Debug, PartialEq, Eq)]
pub struct TripletSyntax {
    pub id: u8,
    /// Byte 2 that selects this form, when the ID has several (FOCA X'63').
    pub qualifier: Option<u8>,
    /// Index of its definition in `triplet_variants(id)`.
    pub variant: u8,
    pub fields: &'static [FieldDef],
    /// Fields repeated after `fields` up to the triplet's end.
    pub repeat: Option<&'static Repeat>,
}

pub(super) const M: bool = true;
pub(super) const O: bool = false;

pub(super) const fn field(
    offset: u16,
    len: u16,
    ty: FieldType,
    name: &'static str,
    meaning: &'static str,
    mandatory: bool,
) -> FieldDef {
    FieldDef {
        offset,
        len: Len::Fixed(len),
        name,
        ty,
        meaning,
        mandatory,
    }
}

/// Field running to the end of its area.
pub(super) const fn rest(
    offset: u16,
    ty: FieldType,
    name: &'static str,
    meaning: &'static str,
    mandatory: bool,
) -> FieldDef {
    FieldDef {
        offset,
        len: Len::Rest,
        name,
        ty,
        meaning,
        mandatory,
    }
}

pub(super) const fn reserved(offset: u16, len: u16, mandatory: bool) -> FieldDef {
    field(
        offset,
        len,
        FieldType::Reserved,
        "Reserved",
        "Reserved; should be zero",
        mandatory,
    )
}

/// One-bit flag with its two meanings.
pub(super) const fn flag(
    bit: u8,
    name: &'static str,
    values: &'static [(u32, &'static str)],
) -> BitDef {
    BitDef {
        first: bit,
        width: 1,
        name,
        values,
    }
}

/// Structured Field Introducer (MO:DCA table 6, p. 20).
pub static INTRODUCER: &[FieldDef] = &[
    field(
        0,
        2,
        FieldType::Ubin,
        "SFLength",
        "Total length of the structured field including the length of the introducer",
        M,
    ),
    field(
        2,
        3,
        FieldType::Code(&[]),
        "SFTypeID",
        "A three-byte code that uniquely identifies the structured field",
        M,
    ),
    field(
        5,
        1,
        FieldType::Bits(&[
            flag(
                0,
                "ExtFlag",
                &[
                    (0, "No SFI extension exists"),
                    (1, "SFI extension is present"),
                ],
            ),
            flag(
                2,
                "SegFlag",
                &[(0, "Data is not segmented"), (1, "Data is segmented")],
            ),
            flag(
                4,
                "PadFlag",
                &[
                    (0, "No padding data exists"),
                    (1, "Padding data is present"),
                ],
            ),
        ]),
        "FlagByte",
        "Used to indicate whether an extension, segmentation, or padding is in use",
        M,
    ),
    reserved(6, 2, M),
];

/// Introducer extension, present if ExtFlag is set (MO:DCA table 6, p. 21).
pub static EXTENSION: &[FieldDef] = &[
    field(
        0,
        1,
        FieldType::Ubin,
        "ExtLength",
        "Length of the extension including the length of ExtLength itself",
        O,
    ),
    rest(1, FieldType::Undf, "ExtData", "Reserved", O),
];

/// Tlength and Tid, at the start of every triplet (MO:DCA ch. 6, p. 360).
pub static TRIPLET_HEADER: &[FieldDef] = &[
    field(
        0,
        1,
        FieldType::Ubin,
        "Tlength",
        "Length of the triplet, including Tlength",
        M,
    ),
    field(
        1,
        1,
        FieldType::Code(&[]),
        "Tid",
        "Identifies the triplet",
        M,
    ),
];

/// Padding: its length is in the last byte, or in the 2 bytes before a final X'00'
/// (MO:DCA ch. 3, p. 24).
pub static PADDING: FieldDef = rest(
    0,
    FieldType::Undf,
    "Padding",
    "Padding data, ending with its own length",
    O,
);

/// Shared code tables.
pub(super) static ROTATION: &[(u32, &str)] = &[
    (0x0000, "0 degrees"),
    (0x2D00, "90 degrees"),
    (0x5A00, "180 degrees"),
    (0x8700, "270 degrees"),
];

pub(super) static UNIT_BASE: &[(u32, &str)] = &[(0x00, "10 inches"), (0x01, "10 centimeters")];
