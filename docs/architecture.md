# afpeek-core architecture

`afpeek-core` is afpeek's AFP library. It has no UI dependency: the TUI, and later the CLI and MCP server, are only clients. It is designed to be published and reused on its own (see `README.md`, "Layout").

Page numbers refer to the references in `docs/references/`, as printed pages.

## Principles

1. **Everything works on `&[u8]`.** The mmap provides a slice of the whole file; the core reads it without copying.
2. **The core is synchronous and spawns no threads.** Long tasks (indexing, search) progress in steps through `advance(budget)`, which resumes where it stopped. Each frontend decides how to run them: a background thread for the TUI, one go for the CLI, an async task for the MCP server.
3. **Everything decoded carries its byte range in the file.** One structure drives the colored hex boxes, the decoded view, their synchronization and the info sheets. Editing and extraction will rely on it too.
4. **Format errors never stop processing.** Only opening the file returns a `Result`. Everything else returns a result along with a list of `Anomaly`.
5. **No startup work beyond what is needed.** The registry is made of `static` tables (nothing to parse at launch). Only the index is built, and the UI can use it before it is complete.

## Modules

```
afpeek-core
├── file        AfpFile: the memory-mapped file
├── envelope    Envelope, detect(): splitting the file into records
├── introducer  Introducer, SfId, SfLayout
├── raw         RawEdits: bytes of the whole file changed, whatever its structure
├── registry    SfDef, TripletDef, SfType, SfCategory, Spec, syntax: field descriptions
├── ebcdic      CodePage, decode()
├── index       IndexBuilder, Index, Record
├── tree        Tree, Node, NodeId, RecIdx: the hierarchy
├── decode      Decoded, Part, PartDef, Role, Value: on-demand decoding
│   ├── stream  object data over several records, units cut by a record
│   ├── ptoca   PTOCA control sequences and code points
│   ├── ioca    IOCA self-defining fields, across IPDs
│   ├── goca    GOCA segments and drawing orders, across GADs; GDD parameters
│   └── bcoca   BCOCA symbol descriptor and symbol data, with special functions
├── describe    describe(): one line saying what a record holds
├── edit        Edits, Save: pending changes and writing the file with them
├── extract     Extraction, Format: writing a part of the file on its own
├── search      Query, Searcher, Hit, TextEncoding
├── summary     Summary, Counts: what the file holds, counted while indexing
├── text        (private) the text of PTX records, for describe, search and decode
└── anomaly     Anomaly, AnomalyKind
```

External dependencies: `memmap2`, and `memchr` for search.

### file

`AfpFile::open(path) -> io::Result<AfpFile>` and `bytes() -> &[u8]`. The file is never fully loaded: the OS pages it in on demand.

### envelope: splitting the file into records

AFP files do not all share the same envelope:

- **Structured field stream**: each record starts with `0x5A`, followed by an introducer whose length gives the next record's position. The most common case.
- **Length-prefixed records** (RDW, from z/OS variable-format transfers): each record is preceded by a 4-byte RDW (2-byte length including itself, 2 zero bytes), then the `0x5A`. Records not starting with `0x5A` are line data. Empty records (RDW length 4) are allowed.
- **Mixed documents** (Line Data ch. 4, p. 40, "X'5A' Carriage Control Character"): line data records sit between structured fields. `0x5A` is then a control character telling a structured field from a data line. A data line can only be delimited if the envelope allows it: length prefix, or line separator in stream format (Line Data ch. 2, p. 5).

```rust
pub enum Envelope { Sf, Rdw, /* later: LineStream { separator } */ }
pub fn detect(data: &[u8]) -> Envelope;
```

`detect` walks the first 16 records under each envelope and keeps the one chaining the most valid records (default `Sf`). Under RDW, the RDW frames the record: an introducer length that disagrees is reported, not followed.

### introducer

`SfLayout` splits a structured field into physical parts (MO:DCA ch. 3, p. 24):

```rust
pub struct SfLayout {
    pub prefix: Range<u64>,              // 0x5A, plus RDW if any
    pub introducer: Range<u64>,          // 8 bytes
    pub extension: Option<Range<u64>>,   // flag bit 0; first byte is its length (≤ 255)
    pub data: Range<u64>,
    pub padding: Option<Range<u64>>,     // flag bit 4; length in the last byte,
                                         // or in the 2 bytes before a final X'00'
}
impl SfLayout { pub fn compute(file: &[u8], rec: &Record) -> (SfLayout, Vec<Anomaly>); }
```

Computed on demand, since the padding length requires reading the end of the field. Inconsistent lengths are reported and clamped, so every range stays inside the file; a zero extension length still covers its own length byte.

### registry: data-driven field descriptions

Names of every field:

```rust
pub struct SfDef { pub id: SfId, pub acronym: &'static str, pub name: &'static str,
                   pub status: Status, pub spec: Spec }
pub struct TripletDef { pub id: u8, pub name: &'static str, pub status: Status, pub spec: Spec }
pub struct Spec { pub doc: SpecDoc, pub page: u16 }   // SpecDoc: Modca, Foca, LineData
pub enum Status { Current, Coexistence, Obsolete, Retired }

pub fn sf(id: SfId) -> Option<&'static SfDef>;           // binary search
pub fn sf_by_acronym(acronym: &str) -> Option<&'static SfDef>;
pub fn triplet(id: u8) -> Option<&'static TripletDef>;   // first current definition
pub fn triplet_variants(id: u8) -> &'static [TripletDef];
pub fn display_name(id: SfId) -> Cow<'static, str>;     // falls back to "type / category"
SfType::of(id)      // Begin, End, Descriptor, Data… (type code)
SfCategory::of(id)  // Page, Document, Image… (category code)
```

Sources: MO:DCA tables 53 and 55, FOCA tables 22 and 23, Line Data appendix B. Font, line data and IPDS structured fields have their IDs registered in MO:DCA but their syntax defined in their own reference, hence `Spec` names the document as well as the page. Some triplet IDs have several definitions (retired variants, FOCA meanings), so `triplet_variants` returns them all.

Syntax, for the fields described so far, mirrors the references' syntax tables (Offset, Type, Name, Range, Meaning, M/O columns). It lives in tables of its own, keyed by ID, so the generated name tables stay untouched and a field is described when its syntax is transcribed:

```rust
pub fn sf_syntax(id: SfId) -> Option<&'static SfSyntax>;
pub fn triplet_syntax(id: u8) -> Option<&'static TripletSyntax>;   // first form
pub fn triplet_form(id: u8, byte2: Option<u8>)                      // definition and syntax
    -> (Option<&'static TripletDef>, Option<&'static TripletSyntax>);

pub struct SfSyntax { pub id: SfId, pub fields: &'static [FieldDef], pub tail: Tail }
pub enum Tail { None, Triplets, Groups(&'static GroupDef), Controlled(&'static Controlled), Keywords(&'static [SequenceDef]) }
pub struct GroupDef { pub length: GroupLength, pub fields: &'static [FieldDef], pub triplets: bool,
                      pub repeat: Option<&'static Repeat> }
pub enum GroupLength { Leading(u8), Field(u16), Fixed(u16), Counted { at: u16, unit: u16 }, Control }
/// Groups set by byte `offset` of an earlier SF `control` of the resource (FOCA).
pub struct Controlled { pub control: SfId, pub offset: u16, pub default: u8,
                        pub formats: &'static [(Option<u8>, &'static GroupDef)] }
pub struct TripletSyntax { pub id: u8, pub qualifier: Option<u8>, pub variant: u8,
                           pub fields: &'static [FieldDef] }   // after Tlength, Tid
pub struct FieldDef {
    pub offset: u16, pub len: Len, pub name: &'static str,   // Len: Fixed(n) or Rest ("n")
    pub ty: FieldType, pub meaning: &'static str, pub mandatory: bool,
}
pub enum FieldType {
    Char, Ubin, Sbin, Undf, Reserved,
    Code(&'static [(u32, &'static str)]),
    Bits(&'static [BitDef]),            // bit ranges with their values
    Gid,                                // FQN name: CHAR, OID or URL by FQNFmt
}
```

The introducer, its extension, the triplet header and padding are described the same way (`INTRODUCER`, `EXTENSION`, `TRIPLET_HEADER`, `PADDING`).

Described today: every structured field and triplet of `sample.afp` (MO:DCA ch. 5 and 6), that is Begin and End of documents, page groups, pages, resources, resource groups, page segments, objects and environment groups; MCF, MDR, MPO, MIO, MPS, IMM, IPS, IPO, IOB, OBD, OBP, PGD, TLE, NOP, and the data and descriptor fields whose content belongs to an OCA (PTX, IPD, GAD, OCD, PTD, IDD, GDD), kept as UNDF unless an OCA decoder reads them. Triplets X'01', X'02', X'04', X'10', X'1F', X'21', X'24', X'26', X'36', X'43', X'4B', X'4C', X'5D', X'8B'. Tests check that tables are sorted, registered, and that fields neither overlap nor run past their bits.

`SfSyntax::content: Option<Content>` names the object content architecture of the field's last parameter, decoded by a submodule of `decode`: `Content::Ptoca` on PTX, `Content::Ioca` on IPD, `Content::IocaDescriptor` on IDD, `Content::Goca` on GAD, `Content::GocaDescriptor` on GDD, `Content::Bcoca` on BDA, `Content::BcocaDescriptor` on BDD.

Units of object data (PTOCA control sequences, IOCA self-defining fields, GOCA orders) share one type, with the same `FieldDef`s:

```rust
pub struct SequenceDef { pub code: u16, pub acronym: &'static str, pub name: &'static str,
                         pub spec: Spec, pub fields: &'static [FieldDef],
                         pub repeat: Option<&'static Repeat> }
/// Fields repeated from `offset` to the unit's end, `size` bytes each (GOCA points).
pub struct Repeat { pub offset: u16, pub size: u16, pub first: u16, pub label: &'static str,
                    pub fields: &'static [FieldDef] }
registry::ptoca::sequence(function: u8) -> Option<&'static SequenceDef>;   // chained (odd) or not
registry::ioca::sdf_def(code: u16) -> Option<&'static SequenceDef>;        // X'70', X'FE92'…
registry::goca::order_def(code: u16) -> Option<&'static SequenceDef>;      // X'C1', X'FEDC'…
registry::goca::gdd_parameter(code: u8) -> Option<&'static SequenceDef>;   // X'F6'…
```

PTOCA (`registry::ptoca`, table 4 p. 25 and ch. 4): all 31 sequences are described. Offsets count from the Control Sequence Prefix as in the unchained syntax tables, so a chained sequence, which has no prefix, keeps the same offsets; GAR, GIR and GOR tables count from LENGTH and are shifted by 2.

IOCA (`registry::ioca`, table 3 p. 22, ch. 5, appendix D for the IDD): the 27 self-defining fields, long format (code, 1-byte length) or extended (`X'FE'` code, 2-byte length, p. 21), offsets as printed from the code; plus the IDD's fixed parameters. Variable lists (band bit counts, color names, tile entries) are kept as one UNDF field.

GOCA (`registry::goca`, table 20 p. 200, ch. 7): the 61 drawing orders, with End Segment (X'71') and Set Pick Identifier (X'43'), which some printers accept as No-Ops (p. 81), and the obsolete Set Marker Precision (appendix C). `Format::of(code)` gives the order format (p. 77): fixed 1-byte (X'00'), fixed 2-byte (bit 0 of the code off, bit 4 on, and X'71' per p. 81), long (code, 1-byte length) or extended (X'FE', qualifier, 2-byte length); an extended order's `code` is X'FE' then its qualifier. Offsets are as printed, from the code. Lists of points, offsets and dashes are a `Repeat`, numbered as in the references (XPOS0 or XPOS1 first); the gradients' color data, whose layout depends on the color space, stays one UNDF field. Also the Begin Segment command (BSI, p. 75) and the GDD's parameters: Set Current Defaults (p. 66, items kept as one UNDF field), Window Specification (p. 182) and the retired Drawing Order Subset (p. 197).

FOCA (`registry::foca`, FOCA ch. 6): the 19 font structured fields of code pages (BCP, CPD, CPC, CPI, ECP), font character sets (BFN, FND, FNC, FNP, FNO, FNI, FNM, FNG, EFN) and coded fonts (BCF, CFC, CFI, ECF), in a table of their own searched after the MO:DCA one. The repeating groups of CFI, CPI, FNI, FNM, FNO and FNP are `Controlled`: their length, or for CPI their format (single- or double-byte code points, with Unicode values for X'FE' and X'FF', p. 135), is a byte of the CFC, CPC or FNC before them; without it, the only or default value the reference gives. FNG pattern data (raster patterns, or outline font objects that may cross into the next FNG) and the FNN's name map stay one UNDF field. The FOCA triplets X'63' (Type 1 and Type 2, selected by byte 2: a `TripletSyntax` with a qualifier and the index of its definition among the ID's variants), X'64', X'6D' and X'79' are described, with X'62' and X'65' from MO:DCA.

BCOCA (`registry::bcoca`, ch. 4): the Bar Code Symbol Descriptor (BSD, table 8 p. 31) and the Bar Code Symbol Data (BSA, table 20 p. 94) as `SequenceDef`s, then the symbol's data. The special-function parameters of the 2D bar codes (p. 99: Aztec Code, Data Matrix, Han Xin Code, Intelligent Mail Package Barcode, MaxiCode, PDF417, QR Code, QR Code with Image) are `SpecialFunctions`, found by bar code type and modifier (`special_functions`): fixed fields from offset 5, then `Counted` fields, each a length then as many bytes (Aztec append ID, Macro PDF417 control block, USPS banner, QR Code with Image's image information blocks, kept as one field). BBC and EBC, and the Color Specification triplet (X'4E', MO:DCA p. 406) that a BDD may carry, are in the MO:DCA tables.

### ebcdic

`CodePage` defaults to `Cp500`, with `Cp037` as an option; each is a static 256-entry `char` table. `decode` converts bytes, `decode_printable` also replaces control characters and drops trailing spaces, for display. The AFPC references do not list code page contents: the tables come from the IBM CDRA mappings as shipped in Python's `cp500` and `cp037` codecs. Later, triplet X'01' (Coded Graphic Character Set Global ID) will give the actual code page.

### index: single incremental pass

```rust
pub struct Record {                   // 16 bytes
    pub offset: u64,                  // record start (prefix included)
    pub length: u16,                  // SF: length from the introducer; line data: data length
    pub id: SfId,                     // SfId::LINE_DATA for a data line
    pub flags: u8,
    pub prefix: u8,                   // 1 (0x5A), 5 (RDW + 0x5A) or 4 (RDW, line data)
}

pub struct IndexBuilder<'a> { … }
impl<'a> IndexBuilder<'a> {
    pub fn new(data: &'a [u8], envelope: Envelope) -> Self;
    /// Indexes at least `budget_bytes`, appending to `out`.
    pub fn advance(&mut self, budget_bytes: usize, out: &mut Index) -> Progress;
}
pub struct Index { pub records: Vec<Record>, pub anomalies: Vec<Anomaly>, pub tree: Tree, pub summary: Summary }
impl Index {
    pub fn build(data: &[u8]) -> Self;                       // detect + index in one go
    pub fn append(&mut self, chunk: Index);
    pub fn at_offset(&self, off: u64) -> Option<RecIdx>;  // binary search; None between records
}
```

`advance` writes into a caller-provided `Index`, so the TUI's indexing thread sends each chunk through a channel and the UI appends it: the index is never held twice. That `Index` is either a fresh chunk or the one the builder has filled so far. Record and node numbers are global across chunks, and a chunk carries the closing of nodes sent earlier, applied by `append`. Anomalies stay sorted by offset across chunks.

The indexing pass:

- records each record;
- resynchronizes after unrecognized bytes and records an anomaly: next `0x5A` in a stream; under RDW, next valid RDW structured field followed by another valid record (to avoid false positives);
- builds the hierarchy with a Begin/End stack, reading the 8-byte name of Begin fields on the way (see tree);
- fills the `Summary` (below).

**Summary.** `Summary` counts records by ID (line data included), inline resources by the ID of their Begin, and index anomalies by `AnomalyKind::name`, each as `Counts<K>` (keys sorted, so chunks merge in `append`). Documents, page groups and pages are the counts of BDT, BNG and BPG; `objects()` keeps the Begins of data objects (MO:DCA p. 105: BBC, BGR, BIM, BOC, BPT, and BII), `references()` the Map and Include fields (MCF, MDR, MPG, MPO, MPS, MMO, IPS, IPG, IOB, IPO). A resource is inline when its Begin is directly inside a BRS, or inside a BRG without one (MO:DCA p. 94–95, figures 31 and 32). Whether a reference is satisfied inline or from an external library needs names matched against BRS names: that comes with the Resources tab, after v1. Records are counted in a dense table of the builder (one increment per record, class D3 IDs by type and category), moved into the chunk's `Summary` at the end of each `advance`: a binary search per record cost 10% of the throughput. The CLI and MCP will print the same `Summary`; the envelope and size come from the builder.

**Performance and memory.** Measured with `cargo run --release -p afpeek-core --example index -- file.afp`, from the page cache: about 4.7 GB/s on `sample.afp` repeated to 620 MB, and 400 MB/s on a worst case of 17-byte fields where 6 records in 7 are a Begin or an End (17 million records, 7 million nodes; 930 MB/s without the tree). With the `Summary` (December 2026, another machine): 4.9 GB/s before and after on `sample.afp` repeated to 775 MB; on the worst case, 265 MB/s before and about 230 MB/s after, of which some 8% remains with the counting disabled (code layout, not measured further). A record costs 16 bytes: a 4 GB file with 200-byte fields on average holds about 20 million of them, i.e. roughly 320 MB of index. A node costs 36 bytes. If needed, the ID could be stored on 2 bytes when it starts with `D3`, bringing a record down to 12 bytes.

### tree: the hierarchy

```rust
pub type RecIdx = u32;   // position in Index::records
pub type NodeId = u32;   // position in Tree::nodes

pub struct Node {
    pub id: SfId,                    // the Begin's ID; its category gives the kind
    pub name: Option<[u8; 8]>,       // raw EBCDIC, decoded for display only
    pub parent: Option<NodeId>,
    pub begin: RecIdx,
    pub last: Option<RecIdx>,        // last record inside, End included; None while open
    pub has_end: bool,               // false if the End is missing
}
impl Tree {
    pub fn pages(&self) -> &[NodeId];                     // "go to page N"
    pub fn page_number(&self, id: NodeId) -> Option<usize>;
    pub fn node_of(&self, rec: RecIdx) -> Option<NodeId>; // breadcrumb for the current position
    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId>;
    pub fn subtree_end(&self, id: NodeId) -> NodeId;      // first node after the descendants
}
```

Nodes live in a flat `Vec` in document order (preorder), each pointing to its parent, so a node's descendants are contiguous and found by binary search on `begin`. No kind enum: the Begin's category (`SfCategory`) and the registry say what a node is.

Every Begin and End field, in MO:DCA, FOCA and Line Data alike, carries its token name in bytes 0–7 (MO:DCA ch. 5, FOCA p. 125, Line Data p. 69). An End normally names its Begin, or gives X'FFFF' to match any (MO:DCA p. 34). Names are not compared yet: an FQN triplet can replace them, so this waits for triplet decoding.

Damaged nesting is reported, never fatal, and anomalies are placed where the indexing pass detects them, so they stay sorted by offset:

- an End closes the innermost open Begin of its category; Begins opened since then are closed just before it with `MissingEnd`;
- an End with no open Begin of its category yields `UnmatchedEnd` and is ignored;
- a Begin of the same category as the innermost open node closes it with `MissingEnd` (a page inside a page means its EPG is missing), except for page groups, which may nest (MO:DCA BNG, p. 151);
- Begins still open at the end of the file are closed there with `MissingEnd`.

### decode: on-demand decoding

Only called for the selected record:

```rust
pub fn decode(data: &[u8], rec: &Record, cp: CodePage) -> Decoded;           // the record alone
pub fn decode_in(data: &[u8], records: &[Record], i: usize, cp: CodePage) -> Decoded;  // with its neighbours

pub struct Decoded { pub def: Option<&'static SfDef>, pub parts: Vec<Part>, pub anomalies: Vec<Anomaly> }
pub struct Part {
    pub range: Range<u64>,
    pub role: Role,
    pub label: Cow<'static, str>,
    pub value: Value,
    pub def: PartDef,                 // None, Field(&FieldDef), Triplet(&TripletDef): the info sheet
    pub children: Vec<Part>,          // the introducer, a triplet or a group holds its fields
}
pub enum Role  { Prefix, Introducer, Extension, Field, Triplet, Group, Sequence, Text, Padding, Unparsed }
pub enum Value {
    None, Text(String), Unsigned(u64), Signed(i64), Bytes,
    Code { raw: u32, meaning: Option<&'static str> },
    Bits { raw: u32, fields: Vec<BitValue> },
}
impl Part { pub fn value_text(&self) -> String; }        // one-line display
impl Decoded { pub fn flatten(&self); pub fn leaves(&self); }
```

- Parts are contiguous and in file order; children exactly cover their parent, and the leaves cover the record (checked on every record of the samples).
- `Role` sets the box color.
- `Unparsed` covers what the registry cannot describe yet: decoding may be partial but never blocks.
- Fixed fields are laid out from the syntax table. A missing trailing optional field is normal (MO:DCA ch. 3, p. 30); a missing mandatory one, or one cut short, yields `ShortField`.
- Triplets are read by a generic loop: 1 length byte (inclusive), 1 ID byte, then data (MO:DCA ch. 6, p. 360). A length below 3 or past the area yields `BadTriplet`, and the rest of the area becomes `Unparsed`. An unknown triplet keeps its Tlength and Tid.
- Repeating groups (MO:DCA ch. 3, p. 28) are cut by their RGLength, a fixed field, a fixed size, a count, or a control field read by `Decoder::control` from the nearest earlier record with that ID, the search stopping at a Begin (FOCA); a bad length yields `BadGroup`. A triplet with several forms is decoded by the form its byte 2 selects.
- The prefix splits into RDW (z/OS record length, not an AFPC definition) and the `0x5A` carriage control. A line data record is its RDW and its text.
- Layout anomalies (`SfLayout`) are included in `Decoded::anomalies`.
- PTOCA (`decode::ptoca`): the data is a stream of control sequences and runs of code points. `2B D3` starts an unchained sequence; an odd function type chains the next one, which starts at its length (p. 36). Each sequence is a `Sequence` part holding its introducer fields and parameters (`PartDef::Sequence`); code points form `Text` parts. A bad length yields `BadSequence` and leaves the rest `Unparsed`; an unknown function type yields `UnknownSequence`; missing mandatory parameters `ShortField`; extra parameters are `Unparsed` (p. 39). Code points are read with the default code page: the active font's encoding (SCFL → MCF → code page) is not resolved yet.
- IOCA (`decode::ioca`): an Image Segment may be split anywhere over consecutive IPDs (IOCA p. 165), and FOP cuts Image Data every 8192 bytes. `decode_in` therefore reads the IPDs from the first of the run as one stream, walks the self-defining fields by their lengths up to the record decoded (headers only, the image data is skipped), and reads a few bytes of the next IPD for a header cut at the end. A field cut by the record is shown with what lies in it, labeled "(continued)" or "(continues)", without anomaly. A field that the last IPD of the run leaves incomplete yields `BadSequence`; an unknown code `UnknownSequence`, once, where the field starts; data after End Segment is ignored (p. 165). The IDD's fixed parameters come first, then its self-defining fields. The TUI decodes with `decode_in`, and decodes the last indexed record again when the index grows.
- Shared by these decoders (`decode::stream`): `Stream` reads ranges of some underlying coordinates as one; `object_data` gathers the run of records around the one decoded; `Decoder::unit` lays out one unit (header, fields, repetitions) clipped to a window, labeling what is cut.
- GOCA (`decode::goca`): GADs may carry partial segments (GOCA p. 188), so their data is one stream, as for IOCA, read a few bytes past the record to see the next segment's flags. Each segment is a `Group` part holding its Begin Segment and orders. An order may end in an appended segment (APP = B'11', p. 76): the data of a segment and of the segments appended to it form a second stream, whose orders are walked by their format; an order split between segments appears in each, labeled "(continued)" or "(continues)". An order left incomplete when no appended segment follows, a segment that the last GAD cuts short, or data that is not a Begin Segment yield anomalies; an unknown order code `UnknownSequence`, and is skipped by its format. The GDD's parameters are long-format units.
- BCOCA (`decode::bcoca`): a BDD holds the BSD, then triplets (BCOCA p. 176); each BDA holds one symbol (p. 175). The BSA's special functions depend on the bar code type and modifier of the object's BDD, which `decode_in` finds by looking back from the BDA, stopping at the object's Begin: without a BDD, everything after the offsets is the symbol's data. A counted field longer than the data yields `ShortField`.

### text and describe: what records say

`text` (private) reads the characters of a PTX without building parts. `Runs` yields the runs of characters of TRN, RPS and free-standing code points, each with the `Gap` before it: none, a move along the line (AMI, RMI), or another line (AMB to another baseline, RMB, BLN, STO). Code points are in the encoding of the active font, which takes the page's font map (MCF, MDR) to know; until that is read, a run is taken as UTF-16BE when its high bytes are control characters in EBCDIC and ASCII (`is_wide`), else as the default code page. The decoder reads PTOCA text and FQN names the same way.

`describe(data, records, i, cp, max) -> Option<String>` gives the line lists show for a record: PTX text (lines separated by ` | `), `name = value` of a TLE, page size of a PGD, text of a NOP or of line data, else the names found in its fields, by repeating group after their local ID (MCF, MDR, MPO), and the position of an include. It stops at `max` characters and decodes nothing beyond 8 KB, since frontends call it for each visible row at each redraw.

### extract: writing a part of the file

`Format::of(index, node)` says what can be written of a node: `Document`, `Records`, `Resource` (a BRS without its envelope), `Content` (object container data), `Text`. `Extraction::new(index, node, format, cp)` lists the byte ranges once, then `advance(data, index, budget, &mut impl Write)` copies them by steps, so that a frontend stays responsive and can cancel. Records are copied, never rebuilt: the envelope is kept, bytes between records are dropped, and a missing End stays missing (`missing_end` tells).

A page as a `Document` takes the resource groups before its BDT, then, in its document and page groups, what comes before it except other pages, groups and links; of the Invoke Medium Maps, only the one in effect, even when an earlier group holds it. The document index is dropped, its offsets being those of the whole document. Resources are all kept, used or not.

### edit: pending changes

`Edits` holds steps (a range of records deleted or restored, a record replaced by new bytes or reverted), undone one by one, and the result: disjoint deleted ranges and replaced records. The file is never modified. `edited(rec)` gives a changed record on its own (its bytes, and a `Record` at offset 0), which `decode` and `describe` read like a one-record file. `save` lists patches by offset, and `Save::advance(data, budget, out)` copies the file with them, bytes outside records included.

- `record(rec)` gives a copy to change byte by byte (`set_byte`, `insert`, `remove`: the record's lengths follow, those inside its data do not) and hand back to `replace`. `in_context` builds the few records decoding needs around it (image, graphics and bar code data, FOCA groups), up to 256 KB.
- `field(rec, n, cp)` gives part `n` of a record (as in `Decoded::flatten`) with what its type allows (`FieldKind`), `set_field` changes it. When the size changes, so do the lengths of the triplet, repeating group (with its own RGLength) and PTOCA control sequences around it; anything else of a fixed size refuses. The record is decoded again to check the value reads back. A Begin and its End are renamed in one step, if they had the same name (MO:DCA p. 34).
- `add_record`, `add_part` and `remove_part` (`edit::add`) add and remove records, triplets and groups. Records added are numbered from 2³¹ and kept by the record of the file they come before, so that those of the file keep their number; they go with an element deleted around them. `registry::structure` gives what is listed first: `triplets_of(id)`, required ones apart, and `contents_of(begin)`; it only guides additions, and reading does without it.
- `restore(rec)` takes back one record's deletion, with what was deleted along, or its changes; it is a step like the others, so it can be undone.
- `deletion(index, rec)` widens a Begin or an End to its whole element; `reference_to` finds a reference kept to a resource or medium map deleted; `breaks_index` tells when a document index no longer holds.
- `fragments` gives the runs of characters of a PTX (`text::Runs`, whose `Holder` tells what holds each), `set_text` replaces one: a TRN is cut in chained ones past 253 bytes (PTOCA p. 115), then the introducer and RDW lengths are set. Text of a glyph layout chain is refused, as glyph IDs are presented instead (p. 122), and that following a lone UCT keeps its length.
- Since encodings are guessed from bytes, the record is read again after a change, which is refused if the text is not the one typed.

### raw: bytes of the whole file

`RawEdits` is a piece table: ranges of the file and of the bytes added, so that a change in a file of several gigabytes costs nothing. `splice` replaces, inserts and removes, `read` gives bytes with their offset in the file (none for those added), `position` and `origin` map offsets both ways, `save` writes by budget. Nothing is recomputed, and the index of the file no longer applies: the TUI keeps these changes apart from `Edits`, and opens the file once written.

### search: incremental search

```rust
pub enum Query {
    SfType(SfId), Name(String), Page(u32), Bytes(Vec<u8>),
    Text { text: String, encoding: TextEncoding, ignore_case: bool },   // Ebcdic(CodePage) | Ascii | Utf16 | Any(CodePage)
    Shown { text: String, cp: CodePage, ignore_case: bool },            // text of PTX records
}
pub struct SearchOptions { pub cp: CodePage, pub case: Case }   // Case: Smart | Sensitive | Insensitive
impl Query { pub fn parse(input: &str, options: &SearchOptions) -> Result<Query, QueryError>; }
pub struct Searcher<'a> { … }
impl<'a> Searcher<'a> {
    pub fn new(data: &'a [u8], query: Query, cp: CodePage) -> Result<Self, QueryError>;
    /// Searches what `index` covers (`indexed` bytes so far), appending to `hits`.
    pub fn advance(&mut self, index: &Index, indexed: u64, budget: usize, hits: &mut Vec<Hit>) -> Progress;
}
pub struct Hit {
    pub rec: Option<RecIdx>,                 // None: bytes between records
    pub range: Range<u64>,
    pub encoding: Option<TextEncoding>,      // text: Ebcdic, Ascii or Utf16, as found
}
impl Hit {
    /// The match and up to `around` bytes each side; None for sf: and page:.
    pub fn context(&self, data: &[u8], index: &Index, query: &Query, cp: CodePage, around: usize) -> Option<Context>;
}
pub struct Context { pub before: String, pub matched: String, pub after: String }
pub struct MatchCounts { pub by_type: Counts<SfId>, pub outside: u64, … }
impl MatchCounts {
    pub fn update(&mut self, index: &Index, hits: &[Hit]);   // counts the hits added since the last call
    pub fn most_first(&self) -> Vec<(SfId, u64)>;
}
```

- `Query::parse` is shared by every frontend: bare text is searched in EBCDIC and in ASCII, `e:` and `a:` pick one, `x:` takes hex (spaces allowed), `sf:` an acronym or a 3-byte ID, `name:` part of a Begin's token name (case ignored), `page:` a page number. Text that an encoding cannot express is an error, or skips that encoding for bare text. Case follows `options.case`, smart by default: ignored unless the text holds an uppercase letter, as vim's `smartcase`, letters with accents included in EBCDIC. `\c` or `\C` anywhere in the text forces it, as in vim.
- `Shown` (`ptx:`) reads the runs of each PTX record: candidates come from `memchr` on the first character, in EBCDIC then ASCII, and the rest is checked across runs. A space matches spaces, a move or a new line; letters may be apart by a move, not by a new line. The match goes from the first character to the last, control sequences included. Matches across two PTX records are not found. On text only, about 100 to 200 MB/s; the rest of the file is skipped, so a whole file goes faster than with bare text.
- `SfType`, `Name` and `Page` walk the index or the tree: near-instant.
- `Bytes` and `Text` scan the mmap, one pattern per encoding, matches merged in file order. An exact pattern uses `memchr::memmem`; ignoring case, each position accepts two bytes, candidates come from `memchr2` on the first one and the rest is checked in place. A slice reads a few bytes past its end so that no match is lost at a boundary. Each hit is mapped to its record through `Index::at_offset`.
- The searcher only looks at what is indexed so far, so a search can start while indexing runs; it completes once the index is complete and everything is searched.
- What frontends list for each match comes from the core: `Hit::context` decodes text in the encoding it was found in (control characters as `·`), shows `x:` bytes in hex and a name as text, within the match's record and, when the match is in its data, within the data, so the introducer is not decoded as text; `MatchCounts` counts matches by record type as they come; `Tree::page_of` gives the page of a record.
- Measured from the page cache on `sample.afp` repeated to 400 MB: about 4.5 GB/s for one pattern, 2 GB/s for bare text (two patterns), 1 to 1.3 GB/s for bare lowercase text, under 10 ms for `sf:` and `name:`.

The TUI runs the searcher in its event loop, 32 MB at a time, so the screen stays responsive. `/` opens the search, the first match after the hex cursor is shown (as in vim, so repeating a search moves on), `n`/`N` move between matches (wrapping), records holding a match are marked and matched bytes highlighted. It keeps at most 100,000 matches. Anomalies moved to `a`/`A`. The hex view's text column reads EBCDIC or ASCII: `t` toggles it, and showing a match switches it to the encoding the match was found in.

### anomaly

`Anomaly { offset: u64, kind: AnomalyKind }` is shared by the envelope, index, tree and decoder, and displays as a short English message. The TUI lists index anomalies as red rows at their offset, marks records whose layout is inconsistent and nodes without End, and jumps between them with `a`/`A`. Kinds so far: `Unrecognized`, `BadLength`, `BadExtension`, `BadPadding`, `MissingEnd`, `UnmatchedEnd`, and from decoding `BadTriplet`, `BadGroup`, `ShortField`, `BadSequence`, `UnknownSequence`, listed in the TUI's info sheet for the selected record.

## Configuration

The core never reads a file: it takes options (`SearchOptions`, the `CodePage` given to `decode` and `Searcher`). Each frontend builds them, the TUI in `crates/afpeek-tui/src/config.rs`, by layers:

1. defaults;
2. `$XDG_CONFIG_HOME/afpeek/config.toml`, or `%APPDATA%\afpeek\config.toml` on Windows, or `~/.config/afpeek/config.toml` (`--config <path>` to pick another, `--no-config` to skip it);
3. command-line options: `--case`, `--code-page`, `--text`, `--boxes`, `--max-matches`, `--view`, `--tree`, `--panel`;
4. in a search, `\c` or `\C`.

```toml
[search]
case = "smart"          # smart, sensitive, insensitive
max_matches = 100000

[display]
code_page = "cp500"     # cp500, cp037
text_column = "ebcdic"  # ebcdic, ascii: hex view text column at startup
boxes = true            # labeled boxes under the bytes of the hex view at startup
view = "summary"        # summary, records, raw: center at startup
tree = true             # the tree at startup
panel = true            # the panel of details at startup
```

`afpeek --print-config` writes this example. The file is read as a plain TOML table (`toml`, no derive), setting by setting: a missing file is silent, an unreadable file, invalid TOML, an unknown setting or a bad value is reported in the status bar at startup, and that setting keeps its default while the others apply. A bad command-line option, typed on purpose, is an error.

## Planned, not built yet

- **Segmented fields** (flag bit 2, MO:DCA ch. 3 p. 24): one parameter spread over consecutive structured fields. The index flags them; reassembly comes with the OCA decoders that need it.
- **More OCA decoders** (after PTOCA, IOCA, GOCA and BCOCA; FOCA fonts are structured fields): submodules of `decode`, selected by `SfSyntax::content`. They also produce `Part`s, so they show up as boxes with no extra UI code. The descriptors (PTD, IDD, GDD) carry OCA data too.
- **Text encoding from fonts**: PTOCA code points follow the active coded font (SCFL local ID, mapped by the MCF to a code page, possibly double-byte or Unicode). Resolving it needs the page's environment, so it waits until the decoder can see beyond the record.
- **Constraints when editing** (step 13): values checked against the Range column of the syntax tables, not transcribed yet; triplets and groups added or removed as a whole.
- **Rendering**: a separate crate, `afpeek-render`, because of its heavy dependencies: blocks first (step 16), whole pages later.

## Tests

- **Synthetic fields**: a test-only structured field builder (`testutil`) produces precise cases (extension, padding, triplets, Begin without End, stray bytes).
- **Samples**: `tests/data/samples/` holds realistic files generated by Apache FOP (resources, page groups, text, images, graphics, embedded font), an RDW variant, a damaged variant, and variants with bar codes and with FOCA fonts (which FOP does not produce), checked by `crates/afpeek-core/tests/samples.rs`. See its README.
- **Real files**: placed in `tests/data/private/`, which is not tracked since they may contain customer data. Tests using them are skipped when the folder is empty.

## Releases

Versions follow [Semantic Versioning](https://semver.org) and are driven by [release-please](https://github.com/googleapis/release-please) from [Conventional Commits](https://www.conventionalcommits.org) (`feat:` bumps the minor version, `fix:` the patch, `feat!:` or a `BREAKING CHANGE:` footer the major; a `Release-As: x.y.z` footer forces a version). All crates share one version, `[workspace.package]` in `Cargo.toml`, and one tag, `vX.Y.Z`.

- `.github/workflows/ci.yml`: `cargo fmt --check`, then clippy and tests with `--locked` on Linux and Windows, on every push to `main` and every pull request.
- `.github/workflows/release.yml`: on every push to `main`, release-please opens or updates a release PR (version, `CHANGELOG.md`). Merging it tags the version and creates the GitHub release; the same workflow then builds `afpeek` and attaches the archives with their SHA-256: `x86_64-unknown-linux-musl` (static, `.tar.gz`) and `x86_64-pc-windows-msvc` (static C runtime, `.zip`). The build runs in the same workflow because events made with the default token trigger no other workflow.
- `release-please-config.json`: `simple` release type (the `rust` one does not follow `version.workspace = true`), with `extra-files` setting the version in `Cargo.toml` and of the workspace crates in `Cargo.lock`, so that `--locked` builds and `nix build` keep working. release-please parses TOML into `{ start, end, value }` nodes, hence the `@.name.value` filter. `.release-please-manifest.json` holds the last released version.
- Repository settings: *Actions → General → Workflow permissions* must allow GitHub Actions to create pull requests. CI does not run on the release PR unless a personal access token is stored as the `RELEASE_PLEASE_TOKEN` secret: a fine-grained token limited to this repository, with *Contents* (tags and releases) and *Pull requests* in read and write; without *Contents* write, the release PR is opened but creating the release fails with "Resource not accessible by personal access token". The token expires: renew it, the secret keeps its name.

## Build order

1. ~~**Registry, first version**: names of all SFs and triplets, `SfType`, `SfCategory`; acronym and name in the TUI.~~ Done.
2. ~~**`SfLayout` and the test builder**: extension and padding, with their anomalies; the index moves to `Record` and the shared `Anomaly` type.~~ Done.
3. ~~**Envelope and incremental index**: `detect`, the RDW variant, `IndexBuilder::advance`, indexing in a TUI thread with a progress bar.~~ Done.
4. ~~**Hierarchy**: the Begin/End stack in the indexing pass, EBCDIC names (`ebcdic`), the tree in the TUI and "go to page N".~~ Done.
5. ~~**Decoding**: `decode` and generic triplets, the full syntax of every field of `sample.afp`. In the TUI, the hex view with labeled boxes under the bytes, the synchronized decoded view and the info sheet.~~ Done.
6. ~~**Search**: `Searcher` and its input in the TUI.~~ Done.
7. ~~**Configuration**: `SearchOptions` in the core; `config.toml` read by the TUI with defaults on error; first settings: search case, default code page, initial text column, maximum matches; matching command-line options.~~ Done.
8. ~~**OCA decoders**, in sub-steps: `SfSyntax::content`, `Part`s for control sequences, orders and segments; reassembly of segmented fields where a decoder needs it.~~ Done.
   1. ~~**PTOCA**: the 31 control sequences and code points of PTX.~~ Done.
   2. ~~**IOCA**: image segments and self-defining fields of IPD (and IDD), across IPDs.~~ Done.
   3. ~~**GOCA**: drawing orders of GAD (and GDD), across GADs and appended segments.~~ Done.
   4. ~~**BCOCA**: bar code data of BDA (and BDD), with the special functions of 2D bar codes; `sample-barcode.afp`.~~ Done.
   5. ~~**FOCA**: font objects (FNC, FNO, FNI, CPC…), with repeating groups set by their control fields and the FOCA triplets; `sample-font.afp`.~~ Done.
9. **Views and panels** (replaced by step 15): the TUI shows one of three views instead of every panel at once, so that it fits an 80×24 terminal and opens on what the file is rather than on raw bytes.
   1. ~~**Views**: `1` Overview (Summary, Tree), `2` Navigate (Tree, List), `3` Inspect (List, Fields, Info, Hex), named in a bar at the top; Enter goes down a level (tree → records → detail), Esc back up. `z` zooms the focused panel to the whole screen, `?` shows the keys of the current view. The view at startup is a `config.toml` setting (Overview by default) with a matching command-line option. The Parts panel becomes Fields.~~ Done. In a narrow list, a record shows its offset, acronym and name only.
   2. ~~**Info navigation**: Info takes the focus like the other panels (in the Tab order of its view) and scrolls (`j`/`k`, PageUp/PageDown, `g`/`G`), with an indicator when it holds more than it shows; the scroll resets when the selected part changes.~~ Done. Every panel that scrolls shows the indicator in its bottom border (`▲▼ 2–8/14`, `view::scroll_indicator`): Info counts wrapped lines, through ratatui's `unstable-rendered-line-info` feature; Records rows, Fields parts, Hex rows of bytes. The folded tree shows the arrows only, since counting its visible rows would walk it. Tab goes column by column, each from the top: in Inspect, down the left column (Records, Fields, Info), then Hex.
   3. ~~**Summary and loading progress**: a `Summary` built by the core during `advance` (envelope, size, documents, page groups, pages, inline and external resources by type, objects by type, anomalies by kind), shared with the CLI and MCP. While a large file is indexed, the Summary shows the bytes done out of the total, throughput and time left, and fills in as chunks arrive; every panel stays usable meanwhile.~~ Done. External resources are counted as references (Map and Include fields) until names are matched (Resources tab). The Summary panel takes the focus and scrolls like Info (`view::TextScroll`); once indexed, it shows how long indexing took. It leaves out the data objects (`objects()`, counted over the whole file, resources included): kept in the core for the CLI and the counts per record type of the Matches tab.
   4. ~~**List tabs**: the Records panel becomes the List, with tabs (Records, Matches, Anomalies) sharing one renderer that builds visible lines only, Enter going to the record. Anomalies lists the index anomalies with counts by kind; layout and decoding anomalies are only known for visible rows, and listing them all would take a background pass through `advance`.~~ Done. `[` and `]` switch tabs (`m`, from any panel, goes to the Matches tab, and back to Records when pressed there), named with their counts in the panel's title (the current one only when the panel is narrow). A tab's selection follows the file: in Matches, the current match (moving there moves the record and hex cursor, as `n`/`N` do); in Anomalies, the last anomaly at or above the selected record. Matches lines show the offset and the record for now; step 10.2 adds the page, the context and the counts.
10. **Search, second round** (TUI on top of the core):
   1. ~~**By record type from the list**: a key on the selected record searches its type (`sf:` with its ID, as vim's `*`), so finding every NOP needs no typing; `sf:` stays available in `/`.~~ Done. `*`, from any panel, searches `sf:` with the acronym when it names the ID back, else the hex ID (unregistered types, `sf:000000` for line data); the match shown is the next record of that type.
   2. ~~**Matches tab**: the matches of the current search in the List's Matches tab (step 9), the number of matches in its title (marked as partial while the search runs, or truncated at `max_matches`), one line per match (offset, record type, page, context) and a summary of the counts per record type. The counts come from the core so the CLI and MCP can reuse them.~~ Done. The title reads `Matches 15…` while searching and `Matches 100000+` once truncated; the counts by type, most first, head the tab; a line shows the match with 16 bytes of context each side (the type's name for `sf:` and `page:`).
   3. ~~**Feedback from real files**: the hex cursor inverted in both columns, records listed with their content (`describe`), completion of `sf:` types (`registry::complete_sf`, those in the file first), `ptx:` search of text as shown.~~ Done.
11. ~~**Compact hex view**: a key toggles the labeled boxes under the bytes, so that without them each row of bytes takes one line and more of the record fits on screen; bytes keep their color by role, and the cursor, the selected part and match highlights work the same. Its initial state is a `config.toml` setting with a matching command-line option.~~ Done. `b`, from any panel; `boxes` under `[display]`, `--boxes on|off`.
12. ~~**Registry beyond the sample**: the syntax of the remaining MO:DCA structured fields and triplets, then Line Data ones.~~ Done: every registered structured field and triplet is described (checked by a test for the fields). To be checked on real files from `tests/data/private/`.
   1. ~~**Form maps**: BFM, BDG, BMM and what they hold (MCC, MMC, MDD, PGP, MFC, MMO, MMT, MMD, MSU, PEC, PFC, PMC), overlays, print files, document index and resource environment group delimiters, the coexistence fields MCF-1, PTD-1 and PGP-1, and the triplets they use; `sample-formmap.afp`.~~ Done. MMC keywords are a `Tail::Keywords`; a triplet may end with repeated fields (`TripletSyntax::repeat`).
   2. ~~**Index and links**: IEL, LLE, IPG, MPG and their triplets; `sample-index.afp`.~~ Done.
   3. ~~**The rest of MO:DCA**: object maps (MBC, MGO, MPT, MCD), IM images, CDD, PPO, obsolete fields, and all triplets.~~ Done. The method-specific data of an Encrypted Object (X'E0') triplet stays raw.
   4. ~~**Line Data**: page definitions, data maps (LND, RCD, XMD), conditional processing, and their triplets (`registry::linedata`); `sample-pagedef.afp`.~~ Done. The content of FNG and the name map of FNN stay raw: they belong with showing characters (step 16).
13. **Extraction and editing** (before the CLI, which will use them):
   1. ~~**Extraction**: a page, page group or resource, the content of an object container, text (`extract`); `x` in the TUI.~~ Done. All inline resources are kept: keeping only those used waits for the Resources tab.
   2. ~~**Pending changes**: deletion of records and elements, undo, saving to a new file, with warnings on dangling references and document indexes (`edit`).~~ Done.
   3. ~~**Text of PTX records**: `e` in the TUI lists the pieces of text and changes one at a time.~~ Done. Moving what follows, or keeping a right alignment, needs the font metrics.
   4. ~~**Bytes of any record**: `E` in the TUI, in the hex view; `U` takes back the changes of one record.~~ Done. Raw on purpose: anomalies tell what no longer fits.
   5. ~~**Fields by type**: `e` in the Fields panel: text, numbers, documented codes, flags, with the lengths of what holds them.~~ Done.
   6. ~~**Adding triplets and structured fields**: a triplet chosen among those the structured field takes, a repeating group, or a record chosen among those its place allows, a Begin coming with its End; each starts with its mandatory fields, then is filled in as any other. Prerequisite: the registry carries the triplets each structured field takes (the "Triplets" tables of MO:DCA ch. 5) and what each element holds (the structure figures of ch. 4).~~ Done (`edit::add`, `registry::structure`). The order and number of records and triplets are not checked.
   7. ~~**Raw view and editing**: the whole file in hex from its first byte, whatever its structure, bytes between records included, with the limits of records marked; its bytes replaced, inserted and removed without anything being recomputed, to repair damaged files or make invalid ones for tests.~~ Done. View `4`, `raw::RawEdits`.
   8. **Constraints** (later): edits go through the decoded structure, never as blind bytes. Each field is edited according to its definition and the constraints the references give it: type, length, range of values, documented codes and bits, reserved fields kept at zero, mandatory fields kept; triplets and repeating groups according to their syntax. A value breaking a constraint is refused, or kept as an anomaly when the user forces it. Adding or removing data (a triplet, a group, text) changes the sizes that hold it: the writer recomputes the record's length in its introducer, and the lengths and counts that enclose the change (triplet length, repeating group length, control sequence and self-defining field lengths, RDW), within the maximum the references set. Edits are replacements overlaid on the file, which is never modified: the result is written to a new file. Prerequisite: the registry carries each field's range (the Range column of the syntax tables, not transcribed yet) and which field holds the length or count of which part.
14. **CLI** (`afpeek-cli`): index, tree, decode, search and extract from the command line, with the shared query syntax and configuration. Its output can be JSON, to be used by other tools: for example every NOP of a file, each with its offset, its page and its content, decoded or in hex. The selection is the query syntax of the search (`sf:NOP`), and records are written as they are found, so that a file of several gigabytes is never held in memory.
15. ~~**Ergonomics: one central view**: instead of four views, a center with what completes it shown on demand.~~ Done, before the CLI. It replaces the views of step 9.
   - The center shows the summary, the records or the raw bytes (`view::View`); the tree (`T`) and the bottom panel (`i`) show and hide, as chosen in `config.toml` at startup.
   - The bottom panel has tabs (`view::Tab`): details (fields and hex), matches, anomalies, changes. It follows the selection, and the center follows it.
   - Info is a popup, on Enter; the record's anomalies show under its fields without it.
   - `view::Screen` says what is shown, which panels Tab goes through and their areas: on a small screen, the tree gives way first, then the bottom panel, unless they have the focus.
   - The most useful keys show at the bottom, every command is found by name with Space (`palette`), and runs as its key would.
16. **Visualizing blocks**: some blocks shown as what they draw, rather than as bytes: images (IOCA), graphics (GOCA), bar codes (BCOCA), font characters (FOCA), in a panel or exported to a file. In `afpeek-render`, because of its dependencies.

Smaller additions, in no order yet:

- **Labels in the raw view**: the labeled boxes of the hex view under the raw bytes too, shown and hidden with `b`. The records in sight are decoded, and no others, the last ones kept so that moving does not decode them again; a record whose bytes were changed has none, its structure being unknown until the file is written and indexed again. Off by default there, since boxes halve the rows.
- **Going to an address from the records**: `:` opens the raw view; from the records, it should select the record holding the address and put the hex cursor on it, without leaving them.
- **Selecting bytes** (later): from the cursor, by moving, or from one address to another, in the raw view and the hex view; then copying them (hex or text), writing them to a file, replacing or removing them in one change, searching them.

After v1: a **Resources** tab in the List (name, type, inline or external, uses), which needs each reference (MCF, IPS, IPO, IOB) linked to its resource and prepares extraction.

v1 is released after step 10, with Linux and Windows binaries attached to GitHub releases, versions and changelog by release-please, CI on both platforms, the configuration file under `%APPDATA%` on Windows and `--version` (see Releases). The MCP server and the rendering of whole pages remain unordered.
