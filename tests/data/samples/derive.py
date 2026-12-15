"""Derives sample-rdw.afp and sample-damaged.afp from sample.afp.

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
