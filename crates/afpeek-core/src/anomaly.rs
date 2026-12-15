//! Format problems found while reading. They are reported, never fatal.

use crate::introducer::SfId;
use crate::registry;

/// A problem at a given file offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anomaly {
    pub offset: u64,
    pub kind: AnomalyKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnomalyKind {
    /// Bytes forming no valid record, skipped up to the next plausible one.
    Unrecognized { skipped: u64 },
    /// Length shorter than the introducer or past end of file.
    BadLength { length: u16 },
    /// Extension length of 0, or extending past the end of the field.
    BadExtension { length: u8 },
    /// Padding length of 0, or larger than the data area.
    BadPadding { length: u16 },
    /// Begin `id` at offset `begin` has no End: found where the next record proves it,
    /// or at the end of file (MO:DCA ch. 4).
    MissingEnd { id: SfId, begin: u64 },
    /// End with no open Begin of its category.
    UnmatchedEnd { id: SfId },
    /// Triplet length below 3 or past the end of its area (MO:DCA ch. 6, p. 360).
    BadTriplet { length: u8 },
    /// Repeating group length of 0, shorter than its RGLength, or past the end of its area.
    BadGroup { length: u16 },
    /// Mandatory field missing, or cut short by the end of its area.
    ShortField { name: &'static str },
    /// Length of a unit of object data (PTOCA control sequence, IOCA self-defining
    /// field…) too short, or past the end of the data.
    BadSequence { length: u16 },
    /// Code of a unit of object data not in its architecture.
    UnknownSequence { code: u16 },
}

impl Anomaly {
    pub fn new(offset: u64, kind: AnomalyKind) -> Self {
        Self { offset, kind }
    }
}

impl std::fmt::Display for AnomalyKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AnomalyKind::Unrecognized { skipped } => {
                write!(f, "{skipped} unrecognized bytes skipped")
            }
            AnomalyKind::BadLength { length } => write!(f, "invalid length {length}"),
            AnomalyKind::BadExtension { length } => write!(f, "invalid extension length {length}"),
            AnomalyKind::BadPadding { length } => write!(f, "invalid padding length {length}"),
            AnomalyKind::MissingEnd { id, begin } => {
                write!(f, "missing End for {} at {begin:X}", acronym(*id))
            }
            AnomalyKind::UnmatchedEnd { id } => write!(f, "{} without Begin", acronym(*id)),
            AnomalyKind::BadTriplet { length } => write!(f, "invalid triplet length {length}"),
            AnomalyKind::BadGroup { length } => {
                write!(f, "invalid repeating group length {length}")
            }
            AnomalyKind::ShortField { name } => write!(f, "{name} missing or cut short"),
            AnomalyKind::BadSequence { length } => write!(f, "invalid sequence length {length}"),
            AnomalyKind::UnknownSequence { code } if *code > 0xFF => {
                write!(f, "unknown code X'{code:04X}'")
            }
            AnomalyKind::UnknownSequence { code } => write!(f, "unknown code X'{code:02X}'"),
        }
    }
}

fn acronym(id: SfId) -> std::borrow::Cow<'static, str> {
    registry::sf(id).map_or_else(|| id.to_string().into(), |d| d.acronym.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display() {
        let kind = AnomalyKind::Unrecognized { skipped: 7 };
        assert_eq!(kind.to_string(), "7 unrecognized bytes skipped");
        let id = SfId([0xD3, 0xA8, 0xAF]);
        let kind = AnomalyKind::MissingEnd { id, begin: 0x1F };
        assert_eq!(kind.to_string(), "missing End for BPG at 1F");
        let kind = AnomalyKind::UnmatchedEnd {
            id: SfId([0xD3, 0xA9, 0x01]),
        };
        assert_eq!(kind.to_string(), "D3A901 without Begin");
    }
}
