//! Test-only builder for structured fields.

use crate::introducer::{CARRIAGE_CONTROL, INTRODUCER_LEN, Introducer};

/// How padding states its length (MO:DCA ch. 3, p. 24).
#[derive(Clone, Copy)]
pub enum Padding {
    /// Length in the last byte (1–255 bytes).
    Short(u8),
    /// Length in the 2 bytes before a final X'00' (3–32,759 bytes).
    Long(u16),
}

pub struct SfBuilder {
    id: [u8; 3],
    flags: u8,
    extension: Option<Vec<u8>>,
    data: Vec<u8>,
    padding: Option<Padding>,
    length: Option<u16>,
}

impl SfBuilder {
    pub fn new(id: [u8; 3]) -> Self {
        Self {
            id,
            flags: 0,
            extension: None,
            data: Vec::new(),
            padding: None,
            length: None,
        }
    }

    pub fn data(mut self, data: &[u8]) -> Self {
        self.data = data.to_vec();
        self
    }

    /// Extension data, without its length byte (added by `build`).
    pub fn extension(mut self, ext: &[u8]) -> Self {
        self.extension = Some(ext.to_vec());
        self.flags |= Introducer::FLAG_EXTENSION;
        self
    }

    pub fn padding(mut self, padding: Padding) -> Self {
        self.padding = Some(padding);
        self.flags |= Introducer::FLAG_PADDING;
        self
    }

    /// Raw flag byte, replacing those set by `extension` and `padding`.
    pub fn flags(mut self, flags: u8) -> Self {
        self.flags = flags;
        self
    }

    /// Overrides the computed length, to build broken fields.
    pub fn length(mut self, length: u16) -> Self {
        self.length = Some(length);
        self
    }

    pub fn build(self) -> Vec<u8> {
        let mut body = Vec::new();
        if let Some(ext) = &self.extension {
            body.push(u8::try_from(ext.len() + 1).expect("extension too long"));
            body.extend_from_slice(ext);
        }
        body.extend_from_slice(&self.data);
        match self.padding {
            Some(Padding::Short(n)) => {
                body.extend(std::iter::repeat_n(0, usize::from(n) - 1));
                body.push(n);
            }
            Some(Padding::Long(n)) => {
                body.extend(std::iter::repeat_n(0, usize::from(n) - 3));
                body.extend_from_slice(&n.to_be_bytes());
                body.push(0);
            }
            None => {}
        }

        let length = self
            .length
            .unwrap_or_else(|| u16::try_from(INTRODUCER_LEN + body.len()).expect("field too long"));
        let mut sf = vec![CARRIAGE_CONTROL];
        sf.extend_from_slice(&length.to_be_bytes());
        sf.extend_from_slice(&self.id);
        sf.extend_from_slice(&[self.flags, 0, 0]);
        sf.extend(body);
        sf
    }
}

pub const BDT: [u8; 3] = [0xD3, 0xA8, 0xA8];
pub const EDT: [u8; 3] = [0xD3, 0xA9, 0xA8];
pub const BNG: [u8; 3] = [0xD3, 0xA8, 0xAD];
pub const ENG: [u8; 3] = [0xD3, 0xA9, 0xAD];
pub const BPG: [u8; 3] = [0xD3, 0xA8, 0xAF];
pub const EPG: [u8; 3] = [0xD3, 0xA9, 0xAF];
pub const BPT: [u8; 3] = [0xD3, 0xA8, 0x9B];
pub const NOP: [u8; 3] = [0xD3, 0xEE, 0xEE];
pub const EPT: [u8; 3] = [0xD3, 0xA9, 0x9B];

/// `name` in EBCDIC (CP500), padded with spaces to a token name.
pub fn ebcdic(name: &str) -> [u8; 8] {
    let cp = crate::ebcdic::CodePage::Cp500;
    let mut out = [0x40; 8];
    for (o, c) in out.iter_mut().zip(name.chars()) {
        *o = (0..=255).find(|&b| cp.char(b) == c).expect("not in CP500");
    }
    out
}

/// Wraps `body` in an RDW.
pub fn rdw(body: &[u8]) -> Vec<u8> {
    let len = u16::try_from(body.len() + 4).expect("record too long");
    let mut rec = len.to_be_bytes().to_vec();
    rec.extend_from_slice(&[0, 0]);
    rec.extend_from_slice(body);
    rec
}
