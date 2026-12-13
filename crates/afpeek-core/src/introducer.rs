//! Structured Field Introducer (SFI): the 8 bytes after `0x5A`.

use std::fmt;

/// Carriage control byte preceding each structured field.
pub const CARRIAGE_CONTROL: u8 = 0x5A;
/// Introducer length, excluding `0x5A` and any extension.
pub const INTRODUCER_LEN: usize = 8;

/// 3-byte structured field identifier (`D3 tt cc`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SfId(pub [u8; 3]);

impl SfId {
    /// Class code (byte 1): `D3` for MO:DCA.
    pub fn class_code(self) -> u8 {
        self.0[0]
    }

    /// Type code (byte 2): Begin, End, Descriptor, Data…
    pub fn type_code(self) -> u8 {
        self.0[1]
    }

    /// Category code (byte 3): the component built (page, document…).
    pub fn category_code(self) -> u8 {
        self.0[2]
    }
}

impl fmt::Debug for SfId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SfId({self})")
    }
}

impl fmt::Display for SfId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a:02X}{b:02X}{c:02X}")
    }
}

/// Decoded introducer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Introducer {
    /// Introducer + extension + data + padding, excluding `0x5A`.
    pub length: u16,
    pub id: SfId,
    pub flags: u8,
    pub reserved: u16,
}

impl Introducer {
    /// Bit 0 (MSB): an extension follows the introducer.
    pub const FLAG_EXTENSION: u8 = 0x80;
    /// Bit 2: the data is segmented.
    pub const FLAG_SEGMENTED: u8 = 0x20;
    /// Bit 4: the data ends with padding.
    pub const FLAG_PADDING: u8 = 0x08;

    /// Parses the 8 introducer bytes (without `0x5A`).
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let b: &[u8; INTRODUCER_LEN] = bytes.get(..INTRODUCER_LEN)?.try_into().ok()?;
        Some(Self {
            length: u16::from_be_bytes([b[0], b[1]]),
            id: SfId([b[2], b[3], b[4]]),
            flags: b[5],
            reserved: u16::from_be_bytes([b[6], b[7]]),
        })
    }

    pub fn has_extension(&self) -> bool {
        self.flags & Self::FLAG_EXTENSION != 0
    }

    pub fn is_segmented(&self) -> bool {
        self.flags & Self::FLAG_SEGMENTED != 0
    }

    pub fn has_padding(&self) -> bool {
        self.flags & Self::FLAG_PADDING != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bpg() {
        // BPG (Begin Page), length 16, no flags.
        let raw = [0x00, 0x10, 0xD3, 0xA8, 0xAF, 0x00, 0x00, 0x00];
        let sfi = Introducer::parse(&raw).unwrap();
        assert_eq!(sfi.length, 16);
        assert_eq!(sfi.id.to_string(), "D3A8AF");
        assert!(!sfi.has_extension());
    }

    #[test]
    fn parse_too_short() {
        assert!(Introducer::parse(&[0x00, 0x10, 0xD3]).is_none());
    }
}
