# AFP references

The AFP Consortium (AFPC) specifications are the source for the registry and decoders: fields are never described from memory.

They go in `docs/references/`. They are not tracked (see `.gitignore`), being copyrighted AFPC documents; they can be downloaded freely from afpcinc.org.

## Reading a section

Printed page numbers differ from PDF page numbers. To read a range:

```sh
pdftotext -layout -f <PDF page> -l <PDF page> docs/references/file.pdf -
```

where PDF page = printed page + offset.

| File | Content | Offset | Useful sections (printed pages) |
|---|---|---|---|
| `modca-reference-11.pdf` | **MO:DCA**, the main format (12th edition, August 2026) | +32 | ch. 3 Overview (19): introducer, extension, segmentation, padding, triplets, repeating groups; ch. 4 Objects (81): Begin/End hierarchy; ch. 5 Structured Fields (129): syntax of each SF; ch. 6 Triplets (359); appendix D Registry (637); appendix E (663): tables 53–56, SFs by ID and acronym, triplets by ID and name (PDF pages 695, 699, 702, 705) |
| `ptoca-reference-04.pdf` | **PTOCA**, text (PTX content) | +18 | ch. 3 Overview (9); ch. 4 Data structures: control sequences (33); appendix A MO:DCA environment (163) |
| `ioca-reference-09.pdf` | **IOCA**, images (IPD content) | +18 | ch. 5 Image Segment (23); appendix A Compression (139); appendix D MO:DCA environment (155) |
| `afp-goca-reference-03.pdf` | **GOCA**, graphics (GAD content) | +20 | ch. 7 Commands and drawing orders (73); appendix A MO:DCA environment (179) |
| `bcoca-reference-11.pdf` | **BCOCA**, bar codes (BDA content) | +24 | ch. 4 Data structures (29); appendix B MO:DCA environment (175) |
| `foca-reference-06.pdf` | **FOCA**, fonts (FNC, FNO, FNI, CPC…) | +22 | ch. 3 Referencing fonts (17); ch. 5 Parameters (55); ch. 6 Interchange formats (111); appendix A Font SF and triplet summary (191) |
| `cmoca-reference-02.pdf` | **CMOCA**, color management resources (CMR) | +16 | ch. 5 CMR data architecture (37); appendix A Tag registry (119) |
| `moca-reference-02.pdf` | **MOCA**, metadata objects | +14 | ch. 4 Metadata Object (11); ch. 5 Header attributes (15) |
| `metadata-guide-for-afp-01.pdf` | AFP metadata and tagging | +14 | ch. 3 Tagging structures (5); ch. 4 Tags (7) |
| `presentation-object-subsets-for-afp-03.pdf` | TIFF, JPEG, PNG, SVG subsets allowed in object containers | +4 | one chapter per format (3–17) |
| `linedata-reference-05.pdf` | Line data, mixed documents, Page Definitions | +18 | ch. 2 Line data and MO:DCA (5): record formats; ch. 4 Mixed documents (39); ch. 5 Page Definition and line data SFs (65); appendix B Cross-references (179) |
| `ipds-reference-13.pdf` | IPDS printer protocol | +36 | Mostly for rendering: ch. 15 Triplets (715), appendix C Image compression (1029) |

FOCA, line data and IPDS structured fields have their IDs registered in MO:DCA, but their syntax is defined in their own reference (MO:DCA appendix E note).

## Format notes

- A structured field normally starts with `0x5A`, followed by an **8-byte introducer**: length (2 bytes, big-endian, excluding the `0x5A`), ID (3 bytes, `D3 tt cc`: class, type, category), flags (1 byte), and 2 reserved bytes, sometimes used as a sequence number.
- Flags (MO:DCA ch. 3, p. 21–24): bit 0 = introducer extension, bit 2 = segmented data, bit 4 = padding. Decoding the data depends on them.
- Depending on their origin (mainframe transfer…), some files have an RDW-style record prefix before the `0x5A`. In mixed documents, line data records without `0x5A` sit between structured fields (Line Data ch. 4). The envelope format is detected separately.
- Many fields end with **triplets**: 1 length byte (inclusive), 1 ID byte, then data.
- Names (resources, fonts, overlays…) are **EBCDIC**, usually 8 characters padded with spaces.
- Embedded objects (PTOCA text, IOCA, GOCA, BCOCA, FOCA fonts) have their own grammar inside data structured fields (PTX, IPD, GAD…).
