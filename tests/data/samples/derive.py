"""Derives sample-rdw.afp, sample-damaged.afp, sample-barcode.afp, sample-font.afp
and sample-formmap.afp from sample.afp.

Each damage in sample-damaged.afp is listed in README.md and checked by
crates/afpeek-core/tests/samples.rs.
"""


def records(data):
    pos = 0
    while pos < len(data):
        span = 1 + int.from_bytes(data[pos + 1 : pos + 3], "big")
        yield bytearray(data[pos : pos + span])
        pos += span


def acronym_is(rec, sf_id):
    return rec[3:6] == bytes.fromhex(sf_id)


BDT, EPG, NOP, IMM, EDT = "D3A8A8", "D3A9AF", "D3EEEE", "D3ABCC", "D3A9A8"
FLAG_EXTENSION, FLAG_PADDING = 0x80, 0x08

recs = list(records(open("sample.afp", "rb").read()))

# RDW envelope: every record behind an RDW, plus two line data records
# (mixed document) between the resource group and the document.
def rdw(body):
    return (len(body) + 4).to_bytes(2, "big") + b"\0\0" + bytes(body)

lines = [rdw("LINE DATA RECORD 1".encode("cp500")), rdw("LINE DATA RECORD 2".encode("cp500"))]
first_bdt = next(i for i, r in enumerate(recs) if acronym_is(r, BDT))
out = [rdw(r) for r in recs]
out[first_bdt:first_bdt] = lines
open("sample-rdw.afp", "wb").write(b"".join(out))

# Damaged copy.
damaged = [bytearray(r) for r in recs]
# 1. Extension flag on the first IMM: its first data byte (EBCDIC 'M' = 0xD4)
#    becomes an extension length past the end of the field.
next(r for r in damaged if acronym_is(r, IMM))[6] |= FLAG_EXTENSION
# 2. Padding flag on the first NOP: its last byte (text) becomes a padding length
#    larger than the data.
next(r for r in damaged if acronym_is(r, NOP))[6] |= FLAG_PADDING
# 3. Second EPG removed: page 2 has no End.
epgs = [i for i, r in enumerate(damaged) if acronym_is(r, EPG)]
del damaged[epgs[1]]
# 4. Seven stray bytes before BDT.
first_bdt = next(i for i, r in enumerate(damaged) if acronym_is(r, BDT))
damaged.insert(first_bdt, bytearray(b"\x00\x11\x22\x33\x44\x55\x66"))
# 5. File truncated inside the final EDT (10 of its 17 bytes kept).
assert acronym_is(damaged[-1], EDT)
damaged[-1] = damaged[-1][:10]
open("sample-damaged.afp", "wb").write(b"".join(damaged))

# Bar codes: FOP draws bar codes as graphics, never as BCOCA. Two bar code objects
# are added after the GOCA graphic of page 4, built from the BCOCA Reference
# (BSD p. 31, BSA p. 94, QR Code special functions p. 131) and reusing the
# graphic's object area: a Code 128 symbol, and a QR Code whose BDD carries a
# Color Specification (X'4E') triplet.
BGR, BOG, EOG, OBD, OBP, EGR = "D3A8BB", "D3A8C7", "D3A9C7", "D3A66B", "D3AC6B", "D3A9BB"
BBC, EBC, BDD, BDA = "D3A8EB", "D3A9EB", "D3A6EB", "D3EEEB"


def sf(sf_id, data):
    return b"\x5A" + (len(data) + 8).to_bytes(2, "big") + bytes.fromhex(sf_id) + b"\0\0\0" + data


def first(sf_id):
    return next(r for r in recs if acronym_is(r, sf_id))


def bsd(bar_code, modifier):
    """Same units and extent as the graphic's area (2400 per 10 inches)."""
    return bytes([0x00, 0x00]) + (2400).to_bytes(2, "big") * 2 + bytes.fromhex(
        "046E 02F4 0000"
    ) + bytes([bar_code, modifier, 0xFF]) + bytes.fromhex("FF07 FF FFFF 01 FFFF")


def obp(y):
    """The graphic's Object Area Position, moved down to `y`."""
    rec = bytearray(first(OBP))
    rec[9 + 5 : 9 + 8] = y.to_bytes(3, "big")
    return bytes(rec)


def bar_code(name, y, bdd, bda):
    name = name.encode("cp500")
    oeg = "OEG00001".encode("cp500")
    return [
        sf(BBC, name),
        sf(BOG, oeg),
        bytes(first(OBD)),
        obp(y),
        sf(BDD, bdd),
        sf(EOG, oeg),
        sf(BDA, bda),
        sf(EBC, name),
    ]


# HRI below, symbol at (32, 64).
code128 = bar_code(
    "BCD00001",
    0x300,
    bsd(0x11, 0x02),
    bytes.fromhex("20 0020 0040") + "AFPEEK-128".encode("cp500"),
)
# RGB dark blue; EBCDIC data converted from code page 500, level M, smallest version.
qr = bar_code(
    "BCD00002",
    0x500,
    bsd(0x20, 0x02) + bytes.fromhex("0F 4E 00 01 00000000 08080800 003366"),
    bytes.fromhex("00 0020 0020 80 01 00 01 00 00 00 00 00")
    + "afpeek sample QR Code".encode("cp500"),
)
barcode = [bytes(r) for r in recs]
egr = next(i for i, r in enumerate(barcode) if acronym_is(r, EGR))
barcode[egr + 1 : egr + 1] = code128 + qr
open("sample-barcode.afp", "wb").write(b"".join(barcode))

# Fonts: FOP references printer fonts and embeds TrueType in object containers,
# never FOCA fonts. A code page, a raster font character set and a coded font
# using them are added to the resource group, each in a BRS/ERS, built from the
# FOCA Reference (ch. 6): the font has two 8x8-pel characters, A and space.
BRS, ERS, ERG = "D3A8CE", "D3A9CE", "D3A9C6"
BCP, CPD, CPC, CPI, ECP = "D3A887", "D3A687", "D3A787", "D38C87", "D3A987"
BFN, FND, FNC, FNP, FNO, FNI, FNM, FNG, EFN = (
    "D3A889", "D3A689", "D3A789", "D3AC89", "D3AE89", "D38C89", "D3A289", "D3EE89", "D3A989",
)
BCF, CFC, CFI, ECF = "D3A88A", "D3A78A", "D38C8A", "D3A98A"


def ebcdic(text, width):
    return text.ljust(width).encode("cp500")


def u16(n):
    return n.to_bytes(2, "big", signed=n < 0)


def resource(name, object_type, records):
    """BRS with a Resource Object Type (X'21') triplet, the records, ERS."""
    triplet = bytes([0x0A, 0x21, object_type]) + bytes(7)
    return [sf(BRS, ebcdic(name, 8) + bytes(2) + triplet), *records, sf(ERS, ebcdic(name, 8))]


# Creation date (X'62'): day 349 of 2026, 12:00:00.00.
stamp = bytes([0x11, 0x62, 0x00]) + "02634912000000".encode("cp500")
code_page = resource("T1SAMPLE", 0x41, [
    sf(BCP, ebcdic("T1SAMPLE", 8) + stamp),
    # Two characters, no GCSGID or CPGID assigned, single-byte EBCDIC.
    sf(CPD, ebcdic("AFPEEK SAMPLE CODE PAGE", 32) + u16(8) + (2).to_bytes(4, "big")
        + bytes.fromhex("FFFF FFFF 6100")),
    # Default character: space; CPI groups of 10 bytes; space at X'40'; variable space.
    sf(CPC, ebcdic("SP010000", 8) + bytes.fromhex("00 0A 40 40 08")),
    # Sorted by character ID.
    sf(CPI, ebcdic("LA020000", 8) + bytes.fromhex("00 C1") + ebcdic("SP010000", 8) + bytes.fromhex("00 40")),
    sf(ECP, ebcdic("T1SAMPLE", 8)),
])


def fni(gcgid, pattern):
    """Increment 8, ascender 7, B-space 8, baseline offset 7."""
    return (ebcdic(gcgid, 8) + u16(8) + u16(7) + u16(0) + bytes(2) + u16(pattern)
            + u16(0) + u16(8) + u16(0) + bytes(2) + u16(7))


letter_a = bytes([0x18, 0x24, 0x42, 0x42, 0x7E, 0x42, 0x42, 0x00])
font = resource("C0SAMPLE", 0x40, [
    sf(BFN, ebcdic("C0SAMPLE", 8)),
    # Medium weight and width, 10 points.
    sf(FND, ebcdic("AFPEEK SAMPLE RASTER FONT", 32) + bytes([0x05, 0x05]) + u16(100) * 3
        + bytes(6 + 3 + 15 + 2 + 10) + bytes.fromhex("FFFF FFFF")),
    # Raster (X'05'), uniform boxes, 240 pels per inch, boxes 8x8 (7 + 1),
    # group lengths FNO 26, FNI 28, FNP 22, FNM 8, 16 bytes of patterns.
    sf(FNC, bytes.fromhex("01 05 00 02 00 00 0960 0960") + u16(7) + u16(7)
        + bytes.fromhex("1A 1C 00 000010 16 08 00 00 0960 0960")),
    # Lowercase height 5, cap-M height 7, ascender 7, underscore 1 pel at -2.
    sf(FNP, bytes(2) + u16(5) + u16(7) + u16(7) + u16(0) + bytes(5) + bytes([1, 0])
        + u16(1) + bytes(1) + u16(-2)),
    # 0 degrees, first FNI.
    sf(FNO, bytes(2) + bytes.fromhex("0000") + u16(7) + u16(8) + u16(8) + u16(8)
        + bytes(2) + u16(8) + bytes(2) + u16(8) + u16(8) + u16(10) + u16(0)),
    sf(FNI, fni("LA020000", 0) + fni("SP010000", 1)),
    # Box 8x8 (7 + 1), patterns at offsets 0 and 8.
    sf(FNM, u16(7) + u16(7) + (0).to_bytes(4, "big") + u16(7) + u16(7) + (8).to_bytes(4, "big")),
    sf(FNG, letter_a + bytes(8)),
    sf(EFN, ebcdic("C0SAMPLE", 8)),
])
coded_font = resource("X0SAMPLE", 0x42, [
    sf(BCF, ebcdic("X0SAMPLE", 8)),
    sf(CFC, bytes([0x19, 0x01])),
    # Single-byte section, no specified size.
    sf(CFI, ebcdic("C0SAMPLE", 8) + ebcdic("T1SAMPLE", 8) + bytes(9)),
    sf(ECF, ebcdic("X0SAMPLE", 8)),
])
fonts = [bytes(r) for r in recs]
erg = next(i for i, r in enumerate(fonts) if acronym_is(r, ERG))
fonts[erg:erg] = code_page + font + coded_font
open("sample-font.afp", "wb").write(b"".join(fonts))

# Form map: FOP invokes medium maps and includes an overlay without providing them.
# Both are added to the resource group, under the names the document uses, built
# from the MO:DCA Reference (structures p. 97-102, fields ch. 5, triplets ch. 6),
# and the whole is wrapped in a print file (BPF/EPF). The overlay uses the
# coexistence fields MCF-1 and PTD-1 (p. 625, 628), found in old files.
BPF, EPF, BFM, EFM, BDG, EDG = "D3A8A5", "D3A9A5", "D3A8CD", "D3A9CD", "D3A8C4", "D3A9C4"
BMM, EMM, BMO, EMO = "D3A8CC", "D3A9CC", "D3A8DF", "D3A9DF"
MFC, MCC, MMC, MDD, PEC, PMC = "D3A088", "D3A288", "D3A788", "D3A688", "D3A7A8", "D3A7AF"
MMT, MMD, MMO, MPO, MSU, PGP, PFC = (
    "D3AB88", "D3ABCD", "D3B1DF", "D3ABD8", "D3ABEA", "D3B1AF", "D3B288",
)
BAG, EAG, MCF1, PGD, PTD1 = "D3A8C9", "D3A9C9", "D3B18A", "D3A6AF", "D3A69B"
BPT, PTX, EPT = "D3A89B", "D3EE9B", "D3A99B"


def s24(n):
    return n.to_bytes(3, "big", signed=True)


def triplet(tid, data):
    return bytes([len(data) + 2, tid]) + data


def group(data):
    """Repeating group behind a 2-byte RGLength."""
    return u16(len(data) + 2) + data


def fqn(kind, name):
    return triplet(0x02, bytes([kind, 0x00]) + name.encode("cp500"))


def page(x, y, side, rotation=0, flags=None):
    """PGP group; `flags` are PgFlgs and PMCid."""
    body = s24(x) + s24(y) + u16(rotation) + bytes([side]) + (flags or b"")
    return bytes([len(body) + 1]) + body


# 1440 units per inch; A4.
units = bytes(2) + u16(14400) * 2
a4 = units + s24(11906) + s24(16838) + b"\0"
now = triplet(0x72, bytes(1) + u16(2026) + bytes([12, 17, 12, 0, 0, 1, 1, 0]))
form_map = resource("F1SAMPLE", 0xFE, [
    sf(BFM, ebcdic("F1SAMPLE", 8) + now),
    sf(BDG, ebcdic("DEG00001", 8)),
    # Do not stop on exceptions, report them.
    sf(PFC, bytes(4)
        + triplet(0x74, bytes.fromhex("00 00 0000"))
        + triplet(0x75, bytes.fromhex("02 00 01 00 01 00"))
        + triplet(0x78, bytes.fromhex("02 00000000"))
        + triplet(0x86, bytes.fromhex("02 00 01 0000"))
        + triplet(0x87, bytes.fromhex("02 00000000"))
        + triplet(0x88, bytes.fromhex("02 00 01 0000"))
        + triplet(0x96, bytes.fromhex("02 00 01 0000"))),
    sf(PEC, bytes(2)
        + triplet(0x5A, bytes.fromhex("A8 00 00000000"))
        + triplet(0x95, bytes.fromhex("0000 00 FF 01 02 0000"))
        + triplet(0x97, bytes.fromhex("00 0001 0000"))
        + triplet(0x9E, bytes(2) + "SETUP1".encode("utf-16-be"))),
    sf(MSU, ebcdic("SECRET", 8) + bytes([0, 1])),
    sf(PGP, b"\x01" + page(0, 0, 0x00)),
    sf(MDD, a4),
    # All documents: a staple in the top-left corner.
    sf(MFC, bytes.fromhex("80 00 00 02") + triplet(0x85, bytes.fromhex("01 00 00 02 00 FFFF"))),
    sf(EDG, ebcdic("DEG00001", 8)),
    # Duplex, with a medium overlay on the front.
    sf(BMM, ebcdic("M1LETTER", 8) + triplet(0x45, bytes([0, 1]))),
    sf(MMO, bytes.fromhex("0C 000000 01 00 0000") + ebcdic("O1SAMPLE", 8)),
    sf(MPO, group(fqn(0x84, "O1SAMPLE") + triplet(0x24, bytes([0x02, 1])))),
    sf(MMT, group(fqn(0x11, "PLAIN") + triplet(0x22, bytes.fromhex("40 00000001")))),
    sf(MMD, group(fqn(0x12, "STACKER") + triplet(0x22, bytes.fromhex("42 00000002")))),
    sf(PGP, b"\x01" + page(0, 0, 0x00) + page(0, 0, 0x01)),
    sf(MDD, a4 + triplet(0x68, b"\0")),
    sf(MCC, u16(1) + u16(1) + bytes([0, 1]) + u16(1) + u16(1) + bytes([0, 2])),
    sf(MMC, bytes.fromhex("01 FF E001 E101 E800 E901 F201 F402")),
    sf(MMC, bytes.fromhex("02 FF 9000 9102 E001 E101 E800 E901 F301 F402")),
    sf(PMC, bytes([1, 0]) + triplet(0x6C, b"\xDF" + ebcdic("O1SAMPLE", 8) + s24(720) + s24(720) + u16(0))),
    # Two stitches at 70 and 220 mm on the left edge.
    sf(MFC, bytes.fromhex("80 00 01 05")
        + triplet(0x85, bytes.fromhex("03 00 00 03 02 0005") + u16(70) + u16(220))),
    sf(EMM, ebcdic("M1LETTER", 8)),
    # Two pages side by side on a sheet of the loaded size, two copies.
    sf(BMM, ebcdic("M1INVOIC", 8)),
    sf(PGP, b"\x01" + page(0, 0, 0x10, 0x2D00, bytes([0x40, 0]))
        + page(8419, -100, 0x20, 0x2D00, bytes([0x40, 0]))),
    sf(MDD, units + bytes(6) + b"\x80" + triplet(0x68, b"\x01")),
    sf(MCC, u16(1) + u16(2) + bytes([0, 1])),
    sf(MMC, bytes.fromhex("01 FF F401 FC02")),
    sf(EMM, ebcdic("M1INVOIC", 8)),
    sf(EFM, ebcdic("F1SAMPLE", 8)),
])
overlay = resource("O1SAMPLE", 0xFC, [
    sf(BMO, ebcdic("O1SAMPLE", 8)),
    sf(BAG, ebcdic("AEG00001", 8)),
    # A coded font, then a code page and font character set pair.
    sf(MCF1, bytes.fromhex("1E 000000")
        + bytes([1, 0, 0, 0]) + ebcdic("X0SAMPLE", 8) + b"\xFF" * 16 + u16(0)
        + bytes([2, 0, 0, 0]) + b"\xFF" * 8 + ebcdic("T1V10500", 8) + ebcdic("C0H20000", 8) + u16(0)),
    sf(PGD, units + s24(11906) + s24(16838) + bytes(3)),
    sf(PTD1, units + u16(11906) + u16(16838) + bytes(2)),
    sf(EAG, ebcdic("AEG00001", 8)),
    sf(BPT, ebcdic("PT000001", 8)),
    # AMB 720, AMI 720, SCFL 2, TRN.
    sf(PTX, bytes.fromhex("2BD3 04D3 02D0 04C7 02D0 03F1 02 10DA") + "Sample overlay".encode("cp500")),
    sf(EPT, ebcdic("PT000001", 8)),
    sf(EMO, ebcdic("O1SAMPLE", 8)),
])
formmap = [bytes(r) for r in recs]
erg = next(i for i, r in enumerate(formmap) if acronym_is(r, ERG))
formmap[erg:erg] = form_map + overlay
formmap = [sf(BPF, ebcdic("PF000001", 8) + now), *formmap, sf(EPF, ebcdic("PF000001", 8))]
open("sample-formmap.afp", "wb").write(b"".join(formmap))
