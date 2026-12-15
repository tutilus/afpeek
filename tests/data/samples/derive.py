"""Derives sample-rdw.afp, sample-damaged.afp and sample-barcode.afp from sample.afp.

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
