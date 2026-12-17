//! What goes where: the triplets each structured field takes (the "Triplets" tables
//! of MO:DCA ch. 5), and the structured fields each element holds (the structure
//! figures of MO:DCA ch. 4). For adding them, and nothing else: a file that does
//! otherwise is read all the same.

use crate::introducer::SfId;

const fn id(id: u32) -> SfId {
    let [_, a, b, c] = id.to_be_bytes();
    SfId([a, b, c])
}

/// A triplet ID, then for an FQN (X'02') its type, else 0.
type Use = u16;

pub(super) struct Triplets {
    pub id: SfId,
    /// Always mandatory, once; those mandatory under a condition are `optional`.
    pub required: &'static [Use],
    pub optional: &'static [Use],
}

const fn triplets(sf: u32, required: &'static [Use], optional: &'static [Use]) -> Triplets {
    Triplets {
        id: id(sf),
        required,
        optional,
    }
}

pub(super) struct Contents {
    /// Begin of the element.
    pub id: SfId,
    /// Begins and other fields it holds, NOP aside, which goes anywhere.
    pub holds: &'static [SfId],
}

const fn contents(begin: u32, holds: &'static [SfId]) -> Contents {
    Contents {
        id: id(begin),
        holds,
    }
}

// Sorted by ID (checked by a test).

#[rustfmt::skip]
pub(super) static TRIPLETS: &[Triplets] = &[
    // MFC, p. 278.
    triplets(0xD3A088, &[], &[0x5A00, 0x8500, 0x8E00]),
    // TLE, p. 356.
    triplets(0xD3A090, &[0x020B, 0x3600], &[0x0100, 0x020C, 0x020D, 0x0287, 0x8000]),
    // OBD, p. 313.
    triplets(0xD3A66B, &[0x4300, 0x4B00, 0x4C00], &[0x4E00, 0x7000, 0x7100]),
    // MDD, p. 257.
    triplets(0xD3A688, &[], &[0x6800]),
    // CDD, p. 183.
    triplets(0xD3A692, &[], &[0x4E00, 0x5A00, 0x9A00, 0x9C00]),
    // PGD, p. 323.
    triplets(0xD3A6AF, &[], &[0x4E00, 0x7000, 0x7100]),
    // PEC, p. 319.
    triplets(0xD3A7A8, &[], &[0x5A00, 0x9500, 0x9700, 0x9E00]),
    // PMC, p. 341.
    triplets(0xD3A7AF, &[], &[0x0100, 0x4B00, 0x6C00]),
    // BPS, p. 167.
    triplets(0xD3A85F, &[], &[0x0100, 0x6200, 0x6500, 0x7200]),
    // BOC, p. 155.
    triplets(0xD3A892, &[0x1000], &[0x0100, 0x0201, 0x0241, 0x026E, 0x027E, 0x5700, 0x6200, 0x6500, 0x7200, 0xE000, 0xEA00, 0xFF00]),
    // BPT, p. 169.
    triplets(0xD3A89B, &[], &[0x0100, 0x0201, 0x6200, 0x6500, 0x7200, 0xE000, 0xEA00, 0xFF00]),
    // BPF, p. 161.
    triplets(0xD3A8A5, &[], &[0x0100, 0x0201, 0x1800, 0x5E00, 0x6500, 0x7200, 0x8F00]),
    // BDI, p. 136.
    triplets(0xD3A8A7, &[], &[0x0100, 0x0201, 0x0283, 0x6200, 0x6500, 0x7200]),
    // BDT, p. 138.
    triplets(0xD3A8A8, &[0x0100], &[0x0201, 0x020A, 0x0298, 0x1800, 0x6500, 0x7200, 0x8F00]),
    // BNG, p. 151.
    triplets(0xD3A8AD, &[], &[0x0100, 0x0201, 0x028D, 0x5600, 0x5E00, 0x6500, 0x8300, 0x9D00]),
    // BPG, p. 164.
    triplets(0xD3A8AF, &[], &[0x0100, 0x0201, 0x028D, 0x5600, 0x6500, 0x8100, 0x8300]),
    // BGR, p. 143.
    triplets(0xD3A8BB, &[], &[0x0100, 0x0201, 0x6200, 0x6500, 0x7200, 0xE000, 0xEA00, 0xFF00]),
    // BDG, p. 135.
    triplets(0xD3A8C4, &[], &[0x0100, 0x6500]),
    // BRG, p. 172.
    triplets(0xD3A8C6, &[], &[0x0100, 0x0201, 0x0283, 0x6200, 0x6500, 0x7200]),
    // BOG, p. 160.
    triplets(0xD3A8C7, &[], &[0x0100, 0x6500]),
    // BAG, p. 130.
    triplets(0xD3A8C9, &[], &[0x0100, 0x6500]),
    // BMM, p. 147.
    triplets(0xD3A8CC, &[], &[0x0100, 0x4500, 0x6500]),
    // BFM, p. 141.
    triplets(0xD3A8CD, &[], &[0x0100, 0x6200, 0x6500, 0x7200]),
    // BRS, p. 174.
    triplets(0xD3A8CE, &[0x2100], &[0x0100, 0x0201, 0x0241, 0x026E, 0x027E, 0x1000, 0x6500]),
    // BSG, p. 182.
    triplets(0xD3A8D9, &[], &[0x0100, 0x6500]),
    // BMO, p. 149.
    triplets(0xD3A8DF, &[], &[0x0100, 0x0201, 0x6200, 0x6500, 0x7200]),
    // BBC, p. 131.
    triplets(0xD3A8EB, &[], &[0x0100, 0x0201, 0x6200, 0x6500, 0x7200, 0xE000, 0xEA00, 0xFF00]),
    // BIM, p. 145.
    triplets(0xD3A8FB, &[], &[0x0100, 0x0201, 0x6200, 0x6500, 0x7200, 0xE000, 0xEA00, 0xFF00]),
    // EOC, p. 198.
    triplets(0xD3A992, &[], &[0x0201]),
    // EPT, p. 203.
    triplets(0xD3A99B, &[], &[0x0201]),
    // EPF, p. 200.
    triplets(0xD3A9A5, &[], &[0x0201]),
    // EDI, p. 189.
    triplets(0xD3A9A7, &[], &[0x0201]),
    // EDT, p. 190.
    triplets(0xD3A9A8, &[], &[0x0201]),
    // ENG, p. 196.
    triplets(0xD3A9AD, &[], &[0x0201]),
    // EPG, p. 201.
    triplets(0xD3A9AF, &[], &[0x0201]),
    // EGR, p. 192.
    triplets(0xD3A9BB, &[], &[0x0201]),
    // ERG, p. 204.
    triplets(0xD3A9C6, &[], &[0x0201]),
    // EMO, p. 195.
    triplets(0xD3A9DF, &[], &[0x0201]),
    // EBC, p. 187.
    triplets(0xD3A9EB, &[], &[0x0201]),
    // EIM, p. 193.
    triplets(0xD3A9FB, &[], &[0x0201]),
    // MMT, p. 302.
    triplets(0xD3AB88, &[0x0211, 0x2200], &[0x0100]),
    // MCF, p. 250.
    triplets(0xD3AB8A, &[0x028E, 0x2400], &[0x0100, 0x0284, 0x0285, 0x0286, 0x0207, 0x0208, 0x1F00, 0x2000, 0x2500, 0x2600, 0x5000, 0x5D00, 0x8400]),
    // MCD, p. 248.
    triplets(0xD3AB92, &[0x0400], &[]),
    // MPT, p. 310.
    triplets(0xD3AB9B, &[0x0400], &[]),
    // MPG, p. 305.
    triplets(0xD3ABAF, &[0x0283, 0x0287], &[0x0100, 0x5A00]),
    // MGO, p. 286.
    triplets(0xD3ABBB, &[0x0400], &[]),
    // MDR, p. 259.
    triplets(0xD3ABC3, &[0x02DE], &[0x0100, 0x0284, 0x02CE, 0x02EE, 0x02BE, 0x0285, 0x026E, 0x027E, 0x1000, 0x2000, 0x5000, 0x5A00, 0x8B00, 0x8C00, 0x9100, 0xFF00]),
    // IMM, p. 212.
    triplets(0xD3ABCC, &[], &[0x0100]),
    // MMD, p. 299.
    triplets(0xD3ABCD, &[0x0212, 0x2200], &[0x0100]),
    // MPO, p. 307.
    triplets(0xD3ABD8, &[0x0284, 0x2400], &[0x0100]),
    // MBC, p. 245.
    triplets(0xD3ABEB, &[0x0400], &[]),
    // MIO, p. 287.
    triplets(0xD3ABFB, &[0x0400], &[]),
    // PPO, p. 343.
    triplets(0xD3ADC3, &[0x0284], &[0x0100, 0x02CE, 0x02DE, 0x02BE, 0x0400, 0x1000, 0x4B00, 0x4C00, 0x4E00, 0x5A00, 0x9100, 0x9500, 0x9A00, 0x9C00, 0xFF00]),
    // IPS, p. 237.
    triplets(0xD3AF5F, &[], &[0x0100]),
    // IPG, p. 232.
    triplets(0xD3AFAF, &[0x0283], &[0x0100, 0x0201, 0x5A00]),
    // IOB, p. 214.
    triplets(0xD3AFC3, &[], &[0x0100, 0x0201, 0x0284, 0x02BE, 0x02CE, 0x02DE, 0x02EE, 0x0400, 0x1000, 0x4B00]),
    // IPO, p. 235.
    triplets(0xD3AFD8, &[], &[0x0100, 0x0201]),
    // PFC, p. 321.
    triplets(0xD3B288, &[], &[0x7400, 0x7500, 0x7800, 0x8600, 0x8700, 0x8800, 0x9600]),
    // IEL, p. 210.
    triplets(0xD3B2A7, &[0x02CA, 0x2D00], &[0x0100, 0x020D, 0x0287, 0x028D, 0x5600, 0x5700, 0x5800, 0x5900, 0x5A00, 0x5E00, 0x8100, 0x8300]),
    // LLE, p. 239.
    triplets(0xD3B490, &[], &[0x0100, 0x020C, 0x020A, 0x020D, 0x0283, 0x0287, 0x02B0, 0x02CE, 0x0209, 0x1000, 0x4B00, 0x4D00, 0x8200]),
];

#[rustfmt::skip]
pub(super) static CONTENTS: &[Contents] = &[
    // BPS, p. 93: BBC, BGR, BIM, BII.
    contents(0xD3A85F, &[id(0xD3A8EB), id(0xD3A8BB), id(0xD3A8FB), id(0xD3A87B)]),
    // BII, coexistence, p. 629–635: IOC, IID, ICP, IRD.
    contents(0xD3A87B, &[id(0xD3A77B), id(0xD3A67B), id(0xD3AC7B), id(0xD3EE7B)]),
    // BCP, FOCA ch. 6: CPD, CPC, CPI.
    contents(0xD3A887, &[id(0xD3A687), id(0xD3A787), id(0xD38C87)]),
    // BFN, FOCA ch. 6: FND, FNC, FNM, FNO, FNP, FNI, FNN, FNG.
    contents(0xD3A889, &[id(0xD3A689), id(0xD3A789), id(0xD3A289), id(0xD3AE89), id(0xD3AC89), id(0xD38C89), id(0xD3AB89), id(0xD3EE89)]),
    // BCF, FOCA ch. 6: CFC, CFI.
    contents(0xD3A88A, &[id(0xD3A78A), id(0xD38C8A)]),
    // BOC, p. 123: BOG, BOC, OCD.
    contents(0xD3A892, &[id(0xD3A8C7), id(0xD3A892), id(0xD3EE92)]),
    // BPT, p. 120: BOG, BOC, PTX.
    contents(0xD3A89B, &[id(0xD3A8C7), id(0xD3A892), id(0xD3EE9B)]),
    // BPF, p. 82: BRG, BDI, BDT.
    contents(0xD3A8A5, &[id(0xD3A8C6), id(0xD3A8A7), id(0xD3A8A8)]),
    // BDI, p. 84: IEL, LLE, TLE.
    contents(0xD3A8A7, &[id(0xD3B2A7), id(0xD3B490), id(0xD3A090)]),
    // BDT, p. 83: BOC, IMM, IPG, LLE, BMM, BSG, BPG, BNG.
    contents(0xD3A8A8, &[id(0xD3A892), id(0xD3ABCC), id(0xD3AFAF), id(0xD3B490), id(0xD3A8CC), id(0xD3A8D9), id(0xD3A8AF), id(0xD3A8AD)]),
    // BNG, p. 88: TLE, BOC, IMM, IPG, LLE, BMM, BSG, BPG, BNG.
    contents(0xD3A8AD, &[id(0xD3A090), id(0xD3A892), id(0xD3ABCC), id(0xD3AFAF), id(0xD3B490), id(0xD3A8CC), id(0xD3A8D9), id(0xD3A8AF), id(0xD3A8AD)]),
    // BPG, p. 86: BAG, IOB, IPG, IPO, IPS, LLE, TLE, BBC, BGR, BIM, BOC, BPT, BII.
    contents(0xD3A8AF, &[id(0xD3A8C9), id(0xD3AFC3), id(0xD3AFAF), id(0xD3AFD8), id(0xD3AF5F), id(0xD3B490), id(0xD3A090), id(0xD3A8EB), id(0xD3A8BB), id(0xD3A8FB), id(0xD3A892), id(0xD3A89B), id(0xD3A87B)]),
    // BGR, p. 109: BOG, BOC, GAD.
    contents(0xD3A8BB, &[id(0xD3A8C7), id(0xD3A892), id(0xD3EEBB)]),
    // BDG, p. 98: PFC, PEC, MMO, MSU, PGP, MDD, MFC, MDR.
    contents(0xD3A8C4, &[id(0xD3B288), id(0xD3A7A8), id(0xD3B1DF), id(0xD3ABEA), id(0xD3B1AF), id(0xD3A688), id(0xD3A088), id(0xD3ABC3)]),
    // BRG, p. 94: BRS, BMO, BPS, BFM, BBC, BGR, BIM, BOC, BPT, BDT.
    contents(0xD3A8C6, &[id(0xD3A8CE), id(0xD3A8DF), id(0xD3A85F), id(0xD3A8CD), id(0xD3A8EB), id(0xD3A8BB), id(0xD3A8FB), id(0xD3A892), id(0xD3A89B), id(0xD3A8A8)]),
    // BOG, one list for the groups of all objects, p. 106–123: PEC, OBD, OBP, MBC, MGO, MIO, MPT, MCD, MCF, MDR, BDD, GDD, IDD, PTD, CDD.
    contents(0xD3A8C7, &[id(0xD3A7A8), id(0xD3A66B), id(0xD3AC6B), id(0xD3ABEB), id(0xD3ABBB), id(0xD3ABFB), id(0xD3AB9B), id(0xD3AB92), id(0xD3AB8A), id(0xD3ABC3), id(0xD3A6EB), id(0xD3A6BB), id(0xD3A6FB), id(0xD3B19B), id(0xD3A692)]),
    // BAG, p. 86: PEC, MCF, MDR, MPG, MPO, MPS, PGD, OBD, OBP, PTD.
    contents(0xD3A8C9, &[id(0xD3A7A8), id(0xD3AB8A), id(0xD3ABC3), id(0xD3ABAF), id(0xD3ABD8), id(0xD3B15F), id(0xD3A6AF), id(0xD3A66B), id(0xD3AC6B), id(0xD3B19B)]),
    // BDM, Line Data p. 26: BAG, BDX.
    contents(0xD3A8CA, &[id(0xD3A8C9), id(0xD3A8E3)]),
    // BPM, Line Data p. 26: CCP, BSG, IOB, BDM.
    contents(0xD3A8CB, &[id(0xD3A7CA), id(0xD3A8D9), id(0xD3AFC3), id(0xD3A8CA)]),
    // BMM, p. 102: BOC, MMO, MPO, MMT, MMD, MDR, PGP, MDD, MCC, MMC, PMC, MFC, PEC.
    contents(0xD3A8CC, &[id(0xD3A892), id(0xD3B1DF), id(0xD3ABD8), id(0xD3AB88), id(0xD3ABCD), id(0xD3ABC3), id(0xD3B1AF), id(0xD3A688), id(0xD3A288), id(0xD3A788), id(0xD3A7AF), id(0xD3A088), id(0xD3A7A8)]),
    // BFM, p. 97: BDG, BOC, BMM.
    contents(0xD3A8CD, &[id(0xD3A8C4), id(0xD3A892), id(0xD3A8CC)]),
    // BRS, the resource types of triplet X'21', p. 389: BGR, BBC, BIM, BFN, BCP, BCF, BOC, BPT, BDT, BPS, BMO, BPM, BFM.
    contents(0xD3A8CE, &[id(0xD3A8BB), id(0xD3A8EB), id(0xD3A8FB), id(0xD3A889), id(0xD3A887), id(0xD3A88A), id(0xD3A892), id(0xD3A89B), id(0xD3A8A8), id(0xD3A85F), id(0xD3A8DF), id(0xD3A8CB), id(0xD3A8CD)]),
    // BSG, p. 85: MDR, MPO, PPO.
    contents(0xD3A8D9, &[id(0xD3ABC3), id(0xD3ABD8), id(0xD3ADC3)]),
    // BMO, p. 91: BAG, LLE, TLE, BBC, BGR, BIM, BPT, BOC, IOB, IPS, BII.
    contents(0xD3A8DF, &[id(0xD3A8C9), id(0xD3B490), id(0xD3A090), id(0xD3A8EB), id(0xD3A8BB), id(0xD3A8FB), id(0xD3A89B), id(0xD3A892), id(0xD3AFC3), id(0xD3AF5F), id(0xD3A87B)]),
    // BDX, Line Data p. 26: DXD, LNC, LND, RCD, XMD, FDS, FDX.
    contents(0xD3A8E3, &[id(0xD3A6E3), id(0xD3AAE7), id(0xD3A6E7), id(0xD3A68D), id(0xD3A68E), id(0xD3AAEC), id(0xD3EEEC)]),
    // BBC, p. 106: BOG, BOC, BDA.
    contents(0xD3A8EB, &[id(0xD3A8C7), id(0xD3A892), id(0xD3EEEB)]),
    // BIM, p. 114: BOG, BOC, IPD.
    contents(0xD3A8FB, &[id(0xD3A8C7), id(0xD3A892), id(0xD3EEFB)]),
];
