//! Format problems found while reading. They are reported, never fatal.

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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display() {
        let kind = AnomalyKind::Unrecognized { skipped: 7 };
        assert_eq!(kind.to_string(), "7 unrecognized bytes skipped");
    }
}
