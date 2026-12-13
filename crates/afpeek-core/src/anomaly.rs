//! Format problems found while reading. They are reported, never fatal.

/// A problem at a given file offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anomaly {
    pub offset: u64,
    pub kind: AnomalyKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnomalyKind {
    /// Expected `0x5A` missing; `skipped` bytes up to the next one.
    MissingCarriageControl { skipped: u64 },
    /// Length shorter than the introducer or past end of file.
    BadLength { length: u16 },
    /// Extension length of 0, or extending past the end of the field.
    BadExtension { length: u8 },
    /// Padding length of 0, or larger than the data area.
    BadPadding { length: u16 },
}

impl Anomaly {
    pub fn new(offset: u64, kind: AnomalyKind) -> Self {
        Self { offset, kind }
    }
}
