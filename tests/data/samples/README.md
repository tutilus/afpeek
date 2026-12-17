# AFP samples

Synthetic but realistic AFP files, produced by Apache FOP from `sample.fo`. They contain no real data and are checked by `crates/afpeek-core/tests/samples.rs`.

| File | Content |
|---|---|
| `sample.afp` | 0x5A stream, 4 pages, 205 structured fields, 30 Begin/End nodes, no anomaly. |
| `sample-rdw.afp` | Same records behind RDWs, plus 2 line data records before the document (mixed document). |
| `sample-damaged.afp` | `sample.afp` with the damages listed below. |
| `sample-barcode.afp` | `sample.afp` with two bar code objects added to page 4 (see below). |
| `sample-font.afp` | `sample.afp` with a FOCA code page, font character set and coded font added to the resource group (see below). |
| `sample-formmap.afp` | `sample.afp` in a print file (BPF), with the form map and the overlay it refers to added to the resource group (see below). |
| `sample-index.afp` | `sample.afp` with a document index before the document, and links, preprocessing, an included page and an IM image in it (see below). |
| `sample-pagedef.afp` | A page definition alone in a resource group: 3 data maps, one per kind of line data (see below). |

## What `sample.afp` covers

- **Resource group** (BRG): a page segment (BPS) holding an IOCA image, an IOCA image object, and an embedded TrueType font (DejaVu Sans) in an object container (BOC, 93 OCD).
- **Document** (BDT) with 3 **page groups** (BNG), one per FO page sequence, each preceded by an IMM and TLEs.
- **Pages**: active environment group (MCF, MPO, MPS, PGD, PTD), PTOCA text (PTX) in Helvetica, Times, Courier and DejaVu, page overlay and page segment includes (IPO, IPS), object include (IOB), TLE and NOP, and a GOCA graphic (BGR, GDD, GAD) from SVG: a bar chart drawn in three segments (boxes in areas, a line, a full arc).

Every structured field and triplet it holds has its syntax in the registry: each record decodes with no unparsed byte and no anomaly.

Search is checked on it for each kind of query: `DOC00001` (EBCDIC name on BDT and EDT), `e:Lorem` (PTOCA text), `a:glyf` (a TrueType table tag in the embedded font), `x:D3A8AF`, `sf:BPG`, `name:pgn`, `page:4`; and on `sample-rdw.afp` while it is being indexed.

## Bar codes in `sample-barcode.afp`

FOP draws bar codes as graphics, never as BCOCA, so `derive.py` adds two bar code objects after the GOCA graphic of page 4, built from the BCOCA Reference and reusing the graphic's object area (OBD, OBP):

1. `BCD00001`: Code 128 (type X'11', modifier X'02'), HRI below, data `AFPEEK-128`.
2. `BCD00002`: QR Code (type X'20', modifier X'02') with QR Code special functions (EBCDIC data converted from code page 500, error correction level M), and a Color Specification (X'4E') triplet in its BDD.

Every record decodes with no unparsed byte and no anomaly.

## Fonts in `sample-font.afp`

FOP references printer fonts and embeds TrueType fonts in object containers, never FOCA fonts, so `derive.py` adds three resources at the end of the resource group, each in a BRS/ERS with a Resource Object Type (X'21') triplet, built from the FOCA Reference (ch. 6):

1. `T1SAMPLE`, a single-byte code page (BCP with a Local Date and Time Stamp (X'62') triplet, CPD, CPC, CPI, ECP) mapping `A` and space.
2. `C0SAMPLE`, a raster font character set at 240 pels per inch (BFN, FND, FNC, FNP, FNO, FNI, FNM, FNG, EFN) with two 8×8-pel characters.
3. `X0SAMPLE`, the coded font made of both (BCF, CFC, CFI, ECF).

Every record decodes with no unparsed byte and no anomaly.

## Form map in `sample-formmap.afp`

FOP invokes medium maps and includes an overlay without providing them, so `derive.py` adds them to the resource group under the names the document uses, built from the MO:DCA Reference:

1. `F1SAMPLE`, a form map (BFM) with:
   - a document environment group (BDG): fidelity and presentation environment controls (PFC, PEC), a text suppression (MSU), page position, A4 medium and a corner staple for each document (PGP, MDD, MFC);
   - `M1LETTER`, a duplex medium map: medium overlay, media type and destination (MMO, MPO, MMT, MMD), copies (MCC), one MMC per side, a PMC including the overlay, edge stitches;
   - `M1INVOIC`, two pages side by side (N-up) in two copies.
2. `O1SAMPLE`, an overlay (BMO) whose active environment group uses the coexistence fields MCF-1 and PTD-1 found in old files.

The whole is wrapped in a print file (BPF, EPF). Every record decodes with no unparsed byte and no anomaly.

## Index and links in `sample-index.afp`

FOP writes none of these, so `derive.py` adds them, built from the MO:DCA Reference:

1. `INDEX001`, a document index (BDI, EDI) with one IEL per page group and page, giving its real offset and extent in bytes and structured fields from BDT, and a TLE.
2. A resource environment group (BSG, ESG) preprocessing the overlay (PPO).
3. A link (LLE) from an area of page 1 to page 3.
4. On page 4, a page saved from another document (MPG, IPG), and `IMI00001`, an IM image made of a cell repeated in a 16×16 square (BII, IOC, IID, ICP, IRD, EII).

Every record decodes with no unparsed byte and no anomaly.

## Page definition in `sample-pagedef.afp`

`derive.py` writes `P1SAMPLE` from the Line Data Reference, with a CCP (a medium map invoked on a change, a data map on `TOTAL`) and three data maps:

1. `LINES`, for traditional line data: an LND in the old short format, one with color, conditional processing, a page segment and a bar code, and fixed text (FDS, FDX).
2. `RECORDS`, for record format line data: a page header and a detail RCD, the latter in a filled box, with margins and a page count.
3. `XML`, for XML data: two XMDs selected by their start tag, in UTF-16.

Every record decodes with no unparsed byte and no anomaly.

## Damages in `sample-damaged.afp`

1. Extension flag set on the first IMM: the extension length runs past the field (`BadExtension`).
2. Padding flag set on the first NOP: the padding length exceeds the data (`BadPadding`).
3. Second EPG removed: page 2 has no End (`MissingEnd`, found at the ENG that closes its page group).
4. Seven stray bytes before BDT (`Unrecognized`).
5. File truncated inside the final EDT (`BadLength`, then `Unrecognized`, then `MissingEnd` for the document at the end of file).

Decoding adds one anomaly: the bogus IMM extension swallows the IMM's name (`ShortField`).

## Regenerating

```sh
tests/data/samples/generate.sh
```

It runs FOP with a full JDK through the flake's locked nixpkgs, then `derive.py` for the seven other samples. Output is deterministic.

- `fop.xconf.in`: FOP configuration. IBM core fonts with built-in metrics, plus DejaVu Sans embedded (`@DEJAVU_TTF@` is filled in by the script).
- `logo.png`, `badge.png`: generated test images.
- `S1SAMPLE.psg`: page segment wrapping FOP's IOCA rendering of `logo.png`; FOP substitutes it for `logo.png` in the letter.
