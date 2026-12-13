//! How a file is split into records.

use crate::introducer::{CARRIAGE_CONTROL, INTRODUCER_LEN};

/// Length of a z/OS Record Descriptor Word.
pub const RDW_LEN: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Envelope {
    /// Structured fields back to back, each starting with `0x5A`.
    Sf,
    /// Each record preceded by an RDW: 2-byte length (RDW included), 2 zero bytes.
    /// Records starting with `0x5A` are structured fields, others line data
    /// (mixed documents, Line Data ch. 4).
    Rdw,
}

impl Envelope {
    pub fn name(self) -> &'static str {
        match self {
            Envelope::Sf => "0x5A stream",
            Envelope::Rdw => "RDW",
        }
    }
}

/// Number of leading records checked by [`detect`].
const PROBE_RECORDS: usize = 16;

/// Picks the envelope under which the start of the file chains the most valid
/// records. Defaults to [`Envelope::Sf`].
pub fn detect(data: &[u8]) -> Envelope {
    if probe(data, Envelope::Rdw) > probe(data, Envelope::Sf) {
        Envelope::Rdw
    } else {
        Envelope::Sf
    }
}

/// Count of consecutive valid records from the start, up to [`PROBE_RECORDS`].
fn probe(data: &[u8], envelope: Envelope) -> usize {
    let mut pos = 0;
    let mut count = 0;
    while count < PROBE_RECORDS && pos < data.len() {
        let next = match envelope {
            Envelope::Sf => sf_span(&data[pos..]),
            Envelope::Rdw => rdw_span(&data[pos..]),
        };
        let Some(span) = next else { break };
        pos += span;
        count += 1;
    }
    count
}

/// Span of a well-formed `0x5A` structured field at the start of `data`.
pub(crate) fn sf_span(data: &[u8]) -> Option<usize> {
    if *data.first()? != CARRIAGE_CONTROL || data.get(3) != Some(&0xD3) {
        return None;
    }
    let len = usize::from(u16::from_be_bytes([*data.get(1)?, *data.get(2)?]));
    (len >= INTRODUCER_LEN && len < data.len()).then_some(1 + len)
}

/// Span of a well-formed RDW record at the start of `data`. A structured field
/// inside must fill the record exactly.
pub(crate) fn rdw_span(data: &[u8]) -> Option<usize> {
    let rdw: &[u8; RDW_LEN] = data.get(..RDW_LEN)?.try_into().ok()?;
    let len = usize::from(u16::from_be_bytes([rdw[0], rdw[1]]));
    if len < RDW_LEN || len > data.len() || rdw[2..] != [0, 0] {
        return None;
    }
    let body = &data[RDW_LEN..len];
    if body.first() == Some(&CARRIAGE_CONTROL) && sf_span(body)? != body.len() {
        return None;
    }
    Some(len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{BPG, EPG, SfBuilder, rdw};

    fn sf_file() -> Vec<u8> {
        let mut file = SfBuilder::new(BPG).data(b"PAGE0001").build();
        file.extend(SfBuilder::new(EPG).build());
        file
    }

    #[test]
    fn detects_sf_stream() {
        assert_eq!(detect(&sf_file()), Envelope::Sf);
    }

    #[test]
    fn detects_rdw() {
        let mut file = rdw(&SfBuilder::new(BPG).build());
        file.extend(rdw(b"line data"));
        file.extend(rdw(&SfBuilder::new(EPG).build()));
        assert_eq!(detect(&file), Envelope::Rdw);
    }

    #[test]
    fn defaults_to_sf() {
        assert_eq!(detect(b""), Envelope::Sf);
        assert_eq!(detect(b"not an AFP file"), Envelope::Sf);
    }

    #[test]
    fn rdw_rejects_inconsistent_sf_length() {
        let mut rec = rdw(&SfBuilder::new(BPG).data(b"AB").build());
        rec.extend(b"XX");
        rec[1] += 2; // RDW now longer than the structured field inside
        assert_eq!(rdw_span(&rec), None);
    }
}
