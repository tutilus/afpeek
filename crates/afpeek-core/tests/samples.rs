//! Checks the samples in `tests/data/samples` (see its README).

use std::path::PathBuf;

use afpeek_core::{
    AfpFile, AnomalyKind, CodePage, Counts, Decoded, EditError, Edits, Envelope, Extraction,
    Format, Hit, Index, IndexBuilder, Query, Role, Searcher, SfId, SfLayout, TextEncoding, Tree,
    decode_in, describe, ebcdic,
    edit::{FieldKind, FieldValue},
    envelope,
    registry::{self, SfType},
    search::SearchOptions,
};

fn sample(name: &str) -> AfpFile {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/samples")
        .join(name);
    AfpFile::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn count(index: &Index, acronym: &str) -> usize {
    let id = registry::sf_by_acronym(acronym).unwrap().id;
    index.records.iter().filter(|r| r.id == id).count()
}

/// Layout anomalies of every structured field.
fn layout_anomalies(data: &[u8], index: &Index) -> Vec<AnomalyKind> {
    index
        .records
        .iter()
        .filter(|r| !r.is_line_data())
        .flat_map(|r| SfLayout::compute(data, r).1)
        .map(|a| a.kind)
        .collect()
}

const SF_RECORDS: usize = 205;
const NODES: usize = 30;

fn name(tree: &Tree, id: u32) -> String {
    ebcdic::decode_printable(&tree.node(id).name.unwrap(), CodePage::Cp500)
}

fn acronym(tree: &Tree, id: u32) -> &'static str {
    registry::sf(tree.node(id).id).unwrap().acronym
}

fn page_names(tree: &Tree) -> Vec<String> {
    tree.pages().iter().map(|&p| name(tree, p)).collect()
}

#[test]
fn sample_is_clean() {
    let file = sample("sample.afp");
    let data = file.bytes();
    assert_eq!(envelope::detect(data), Envelope::Sf);
    let index = Index::build(data);
    assert!(index.anomalies.is_empty(), "{:?}", index.anomalies);
    assert!(layout_anomalies(data, &index).is_empty());
    assert_eq!(index.records.len(), SF_RECORDS);
    assert_eq!(index.records.last().unwrap().end(), data.len() as u64);

    // Every record is known to the registry, and Begins match Ends.
    assert!(index.records.iter().all(|r| registry::sf(r.id).is_some()));
    let begins = index
        .records
        .iter()
        .filter(|r| SfType::of(r.id) == SfType::Begin)
        .count();
    let ends = index
        .records
        .iter()
        .filter(|r| SfType::of(r.id) == SfType::End)
        .count();
    assert_eq!(begins, ends);

    // What the sample is meant to cover.
    for (acronym, n) in [
        ("BDT", 1),
        ("BNG", 3),
        ("BPG", 4),
        ("BRG", 1),
        ("BRS", 3),
        ("BPS", 1),
        ("BIM", 2),
        ("BGR", 1),
        ("BOC", 1),
        ("IPS", 1),
        ("IOB", 1),
        ("IPO", 2),
        ("IMM", 2),
        ("TLE", 4),
        ("NOP", 2),
        ("MCF", 4),
        ("PTX", 6),
        ("GAD", 1),
    ] {
        assert_eq!(count(&index, acronym), n, "{acronym}");
    }
}

#[test]
fn sample_tree() {
    let file = sample("sample.afp");
    let index = Index::build(file.bytes());
    let tree = &index.tree;
    assert_eq!(tree.len(), NODES);
    assert!(tree.nodes().iter().all(|n| n.has_end && n.name.is_some()));

    // Resource group first, then the document with 3 page groups.
    let roots: Vec<_> = (0..NODES as u32)
        .filter(|&id| tree.node(id).parent.is_none())
        .collect();
    assert_eq!(roots, [0, 10]);
    assert_eq!(
        (acronym(tree, 0), name(tree, 0)),
        ("BRG", "RG000001".into())
    );
    assert_eq!(
        (acronym(tree, 10), name(tree, 10)),
        ("BDT", "DOC00001".into())
    );
    let groups: Vec<_> = (0..NODES as u32)
        .filter(|&id| tree.node(id).parent == Some(10))
        .collect();
    assert!(groups.iter().all(|&g| acronym(tree, g) == "BNG"));
    assert_eq!(groups.len(), 3);

    assert_eq!(
        page_names(tree),
        ["PGN00001", "PGN00002", "PGN00003", "PGN00004"]
    );
    // The GOCA graphic sits in page 4, inside the third page group.
    let graphic = (0..NODES as u32)
        .find(|&id| acronym(tree, id) == "BGR")
        .unwrap();
    let path: Vec<_> = tree
        .ancestors(graphic)
        .map(|id| acronym(tree, id))
        .collect();
    assert_eq!(path, ["BGR", "BPG", "BNG", "BDT"]);
    let gad = registry::sf_by_acronym("GAD").unwrap().id;
    let gad = index.records.iter().position(|r| r.id == gad).unwrap() as u32;
    assert_eq!(tree.node_of(gad), Some(graphic));
    assert_eq!(
        tree.page_number(tree.ancestors(graphic).nth(1).unwrap()),
        Some(4)
    );
}

#[test]
fn rdw_sample_has_line_data() {
    let file = sample("sample-rdw.afp");
    let data = file.bytes();
    assert_eq!(envelope::detect(data), Envelope::Rdw);
    let index = Index::build(data);
    assert!(index.anomalies.is_empty(), "{:?}", index.anomalies);
    assert!(layout_anomalies(data, &index).is_empty());

    let lines: Vec<_> = index.records.iter().filter(|r| r.is_line_data()).collect();
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|r| r.prefix == 4 && r.length == 18));
    assert_eq!(index.records.len(), SF_RECORDS + 2);
    // Line data sits right before the document.
    let bdt = index
        .records
        .iter()
        .position(|r| r.id == SfId([0xD3, 0xA8, 0xA8]))
        .unwrap();
    assert!(index.records[bdt - 1].is_line_data());

    // Line data does not change the tree.
    assert_eq!(index.tree.len(), NODES);
    assert_eq!(page_names(&index.tree).len(), 4);
}

#[test]
fn damaged_sample_reports_each_damage() {
    let file = sample("sample-damaged.afp");
    let data = file.bytes();
    assert_eq!(envelope::detect(data), Envelope::Sf);
    let index = Index::build(data);

    let kinds: Vec<_> = index.anomalies.iter().map(|a| a.kind).collect();
    assert_eq!(
        kinds,
        [
            // 4. Stray bytes before BDT.
            AnomalyKind::Unrecognized { skipped: 7 },
            // 3. Page 2 lacks its EPG: found at the ENG closing its page group.
            AnomalyKind::MissingEnd {
                id: SfId([0xD3, 0xA8, 0xAF]),
                begin: index.records[150].offset
            },
            // 5. Truncated EDT: bad length, then its remaining bytes,
            // and the document is left open.
            AnomalyKind::BadLength { length: 16 },
            AnomalyKind::Unrecognized { skipped: 9 },
            AnomalyKind::MissingEnd {
                id: SfId([0xD3, 0xA8, 0xA8]),
                begin: index.records[127].offset
            },
        ]
    );
    assert!(index.anomalies.is_sorted_by_key(|a| a.offset));
    assert_eq!(index.anomalies.last().unwrap().offset, data.len() as u64);

    // The tree survives: page 2 ends before the ENG, all 4 pages are found.
    let tree = &index.tree;
    assert_eq!(tree.len(), NODES);
    assert_eq!(page_names(tree).len(), 4);
    let page2 = tree.node(tree.pages()[1]);
    assert!(!page2.has_end);
    assert_eq!(
        tree.node(page2.parent.unwrap()).last,
        Some(page2.last.unwrap() + 1)
    );
    assert!(!tree.node(10).has_end);
    // 1 and 2: IMM extension and NOP padding, found when laying fields out.
    let layout = layout_anomalies(data, &index);
    assert!(
        matches!(
            layout[..],
            [
                AnomalyKind::BadExtension { .. },
                AnomalyKind::BadPadding { .. }
            ]
        ),
        "{layout:?}"
    );
    // 3. One EPG removed, and the truncated EDT is not indexed.
    assert_eq!(count(&index, "EPG"), 3);
    assert_eq!(index.records.len(), SF_RECORDS - 2);
}

/// Decodes every record, checking that its leaves cover it exactly.
/// Acronyms and counts, in ID order.
fn counted(counts: &Counts<SfId>) -> Vec<(&'static str, u64)> {
    counts
        .iter()
        .map(|(id, n)| (registry::sf(id).unwrap().acronym, n))
        .collect()
}

#[test]
fn sample_summary() {
    let file = sample("sample.afp");
    let summary = Index::build(file.bytes()).summary;
    assert_eq!(summary.records.total(), SF_RECORDS as u64);
    assert_eq!(
        (summary.documents(), summary.page_groups(), summary.pages()),
        (1, 3, 4)
    );
    // The page segment, image and object container of the resource group.
    assert_eq!(
        counted(&summary.resources),
        [("BPS", 1), ("BOC", 1), ("BIM", 1)]
    );
    assert_eq!(
        counted(&summary.objects()),
        [("BOC", 1), ("BPT", 6), ("BGR", 1), ("BIM", 2)]
    );
    assert_eq!(
        counted(&summary.references()),
        [
            ("MCF", 4),
            ("MDR", 1),
            ("MPO", 2),
            ("IPS", 1),
            ("IOB", 1),
            ("IPO", 2),
            ("MPS", 1)
        ]
    );
    assert!(summary.anomalies.is_empty());

    // Font resources, line data, and anomalies by kind.
    let file = sample("sample-font.afp");
    let summary = Index::build(file.bytes()).summary;
    let fonts: Vec<_> = counted(&summary.resources)
        .into_iter()
        .filter(|(a, _)| ["BCP", "BFN", "BCF"].contains(a))
        .collect();
    assert_eq!(fonts, [("BCP", 1), ("BFN", 1), ("BCF", 1)]);
    let file = sample("sample-rdw.afp");
    let index = Index::build(file.bytes());
    let lines = index.records.iter().filter(|r| r.is_line_data()).count();
    assert_eq!(index.summary.records.get(SfId::LINE_DATA), lines as u64);
    let file = sample("sample-damaged.afp");
    let summary = Index::build(file.bytes()).summary;
    let kinds: Vec<_> = summary.anomalies.iter().collect();
    assert_eq!(
        kinds,
        [
            ("invalid length", 1),
            ("missing End", 2),
            ("unrecognized bytes", 2)
        ]
    );
}

fn decode_all(data: &[u8], index: &Index) -> Vec<Decoded> {
    index
        .records
        .iter()
        .enumerate()
        .map(|(i, rec)| {
            let d = decode_in(data, &index.records, i, CodePage::Cp500);
            let leaves = d.leaves();
            assert_eq!(leaves[0].range.start, rec.offset);
            assert_eq!(
                leaves.last().unwrap().range.end,
                rec.end().min(data.len() as u64)
            );
            assert!(
                leaves
                    .windows(2)
                    .all(|w| w[0].range.end == w[1].range.start)
            );
            d
        })
        .collect()
}

fn find<'a>(decoded: &'a [Decoded], acronym: &str) -> impl Iterator<Item = &'a Decoded> {
    decoded
        .iter()
        .filter(move |d| d.def.is_some_and(|def| def.acronym == acronym))
}

/// `label=value` of the parts at depth `depth`.
fn values(d: &Decoded, depth: usize) -> Vec<String> {
    d.flatten()
        .into_iter()
        .filter(|&(level, p)| level == depth && p.role == Role::Field)
        .map(|(_, p)| format!("{}={}", p.label, p.value_text()))
        .collect()
}

#[test]
fn sample_decodes_fully() {
    let file = sample("sample.afp");
    let data = file.bytes();
    let index = Index::build(data);
    let decoded = decode_all(data, &index);
    for d in &decoded {
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let unparsed = d
            .flatten()
            .into_iter()
            .any(|(_, p)| p.role == Role::Unparsed);
        assert!(!unparsed, "{}", d.def.unwrap().acronym);
    }

    let bdt = find(&decoded, "BDT").next().unwrap();
    assert_eq!(values(bdt, 0)[0], "DocName=\"DOC00001\"");

    // Each MCF group maps a font with its triplets.
    let mcf = find(&decoded, "MCF").next().unwrap();
    let groups: Vec<_> = mcf.parts.iter().filter(|p| p.role == Role::Group).collect();
    assert!(!groups.is_empty());
    assert!(groups.iter().all(|g| {
        g.children
            .iter()
            .any(|t| t.label == "X'24' Resource Local ID")
    }));

    let ips = find(&decoded, "IPS").next().unwrap();
    assert!(
        values(ips, 0).contains(&"PsegName=\"S1SAMPLE\"".to_owned()),
        "{:?}",
        values(ips, 0)
    );
    let iob = find(&decoded, "IOB").next().unwrap();
    assert!(values(iob, 0).contains(&"ObjType=X'FB' Image (IOCA)".to_owned()));
}

#[test]
fn variants_decode_without_panic() {
    let file = sample("sample-rdw.afp");
    let data = file.bytes();
    let index = Index::build(data);
    let decoded = decode_all(data, &index);
    assert!(decoded.iter().all(|d| d.anomalies.is_empty()));
    let line = decoded.iter().find(|d| d.def.is_none()).unwrap();
    assert_eq!(line.parts[0].label, "RDW");

    let file = sample("sample-damaged.afp");
    let data = file.bytes();
    let index = Index::build(data);
    let kinds: Vec<_> = decode_all(data, &index)
        .iter()
        .flat_map(|d| d.anomalies.iter().map(|a| a.kind))
        .collect();
    // Layout anomalies, and the IMM name swallowed by the bogus extension.
    assert_eq!(
        kinds,
        [
            AnomalyKind::BadExtension { length: 212 },
            AnomalyKind::ShortField { name: "MMPName" },
            AnomalyKind::BadPadding { length: 215 },
        ]
    );
}

/// Acronyms of the records hit by `input`, searched over the whole index.
fn search(data: &[u8], index: &Index, input: &str) -> Vec<&'static str> {
    let query = Query::parse(input, &SearchOptions::default()).unwrap();
    let mut searcher = Searcher::new(data, query, CodePage::Cp500).unwrap();
    let mut hits = Vec::new();
    searcher.advance(index, data.len() as u64, usize::MAX, &mut hits);
    hits.iter()
        .map(|h| {
            let rec = &index.records[h.rec.unwrap() as usize];
            registry::sf(rec.id).unwrap().acronym
        })
        .collect()
}

#[test]
fn sample_search() {
    let file = sample("sample.afp");
    let data = file.bytes();
    let index = Index::build(data);
    let s = |input| search(data, &index, input);
    assert_eq!(s("sf:BPG"), ["BPG"; 4]);
    assert_eq!(s("x:D3A8AF"), ["BPG"; 4]);
    assert_eq!(s("name:pgn"), ["BPG"; 4]);
    assert_eq!(s("name:RES"), ["BRS"; 2]);
    assert_eq!(s("page:4"), ["BPG"]);
    // The document name, in EBCDIC, on BDT and EDT.
    assert_eq!(s("DOC00001"), ["BDT", "EDT"]);
    // A coded font name, in the FQN triplets of the MCFs.
    assert!(s("C0H20000").iter().all(|&a| a == "MCF"));
    // Text in PTOCA, in the font's EBCDIC code page.
    assert!(!s("e:Lorem").is_empty());
    assert!(s("e:Lorem").iter().all(|&a| a == "PTX"));
    // Lowercase ignores case: "Lorem" and "lorem".
    assert!(s("lorem").len() > s("Lorem").len());
    assert!(s("lorem").iter().all(|&a| a == "PTX"));
    // The embedded TrueType font, in ASCII.
    assert_eq!(s("a:glyf"), ["OCD"]);
    // Page 4 places each letter of this font on its own, in UTF-16BE.
    assert!(s("TrueType font: DejaVu").is_empty());
    assert_eq!(s("ptx:TrueType font: DejaVu"), ["PTX"]);
    assert_eq!(s("ptx:lorem").len(), s("lorem").len());
    // Cells of a table row, moved apart.
    assert_eq!(s("ptx:amet statement 9"), ["PTX"]);
}

#[test]
fn search_while_indexing() {
    let file = sample("sample-rdw.afp");
    let data = file.bytes();
    let complete = |input: &str| {
        let index = Index::build(data);
        let query = Query::parse(input, &SearchOptions::default()).unwrap();
        let mut hits = Vec::new();
        Searcher::new(data, query, CodePage::Cp500)
            .unwrap()
            .advance(&index, data.len() as u64, usize::MAX, &mut hits);
        hits
    };
    for input in ["sf:BPG", "name:PGN", "DOC00001", "page:3", "ptx:lorem"] {
        let mut builder = IndexBuilder::new(data, Envelope::Rdw);
        let mut index = Index::default();
        let query = Query::parse(input, &SearchOptions::default()).unwrap();
        let mut searcher = Searcher::new(data, query, CodePage::Cp500).unwrap();
        let mut hits: Vec<Hit> = Vec::new();
        loop {
            let indexed = builder.advance(50_000, &mut index);
            if searcher
                .advance(&index, indexed.done, 30_000, &mut hits)
                .is_complete()
            {
                break;
            }
        }
        assert_eq!(hits, complete(input), "{input}");
    }
}

#[test]
fn sample_text_decodes_into_control_sequences() {
    let file = sample("sample.afp");
    let data = file.bytes();
    let index = Index::build(data);
    let decoded = decode_all(data, &index);
    let mut counts = std::collections::BTreeMap::new();
    let mut text = String::new();
    for ptx in find(&decoded, "PTX") {
        let ptocadat = ptx.parts.last().unwrap();
        assert_eq!(ptocadat.label, "PTOCAdat");
        for seq in &ptocadat.children {
            assert_eq!(seq.role, Role::Sequence, "{}", seq.label);
            let acronym = seq.label.split(' ').next().unwrap().to_owned();
            *counts.entry(acronym.clone()).or_insert(0) += 1;
            if acronym == "TRN" {
                text.push_str(&seq.children.last().unwrap().value_text());
            }
        }
    }
    // FOP writes every code point inside Transparent Data.
    let expected = [
        ("AMB", 183),
        ("AMI", 255),
        ("DBR", 52),
        ("DIR", 9),
        ("NOP", 6),
        ("SCFL", 17),
        ("SEC", 6),
        ("SVI", 62),
        ("TRN", 194),
    ];
    let expected: std::collections::BTreeMap<_, _> =
        expected.iter().map(|&(a, n)| (a.to_owned(), n)).collect();
    assert_eq!(counts, expected);
    assert!(text.contains("Lorem"), "{text}");
}

#[test]
fn sample_images_decode_across_ipds() {
    let file = sample("sample.afp");
    let data = file.bytes();
    let index = Index::build(data);
    let decoded = decode_all(data, &index);
    let labels = |d: &Decoded| -> Vec<String> {
        d.parts
            .last()
            .unwrap()
            .children
            .iter()
            .map(|p| p.label.to_string())
            .collect()
    };
    // FOP cuts Image Data every 8192 bytes: the second image spans 4 IPDs.
    let ipds: Vec<_> = find(&decoded, "IPD").collect();
    assert_eq!(ipds.len(), 6);
    assert_eq!(
        labels(ipds[2]),
        [
            "X'70' Begin Segment",
            "X'91' Begin Image Content",
            "X'94' Image Size",
            "X'95' Image Encoding",
            "X'96' IDE Size",
            "X'9B' IDE Structure",
            "X'FE92' Image Data (continues)",
        ]
    );
    for middle in &ipds[3..5] {
        assert_eq!(
            labels(middle),
            ["X'FE92' Image Data (continued, continues)"]
        );
    }
    assert_eq!(
        labels(ipds[5]),
        [
            "X'FE92' Image Data (continued)",
            "X'93' End Image Content",
            "X'71' End Segment",
        ]
    );
    // Both IDDs declare Function Set 11.
    for idd in find(&decoded, "IDD") {
        let fs = idd.parts.last().unwrap().children.last().unwrap();
        assert_eq!(fs.label, "X'F7' IOCA Function Set Identification");
        assert_eq!(
            fs.children.last().unwrap().value_text(),
            "X'0B' Function Set 11"
        );
    }
}

#[test]
fn sample_graphics_decode_into_segments_and_orders() {
    let file = sample("sample.afp");
    let data = file.bytes();
    let index = Index::build(data);
    let decoded = decode_all(data, &index);
    let gdd = find(&decoded, "GDD").next().unwrap();
    let params: Vec<_> = gdd
        .parts
        .last()
        .unwrap()
        .children
        .iter()
        .map(|p| p.label.to_string())
        .collect();
    assert_eq!(
        params,
        ["X'F7' Drawing Order Subset", "X'F6' Window Specification"]
    );
    assert!(values(gdd, 2).contains(&"XRESOL=2400".to_owned()));

    // FOP draws the SVG bar chart in three segments.
    let gad = find(&decoded, "GAD").next().unwrap();
    let segments = &gad.parts.last().unwrap().children;
    let orders: Vec<Vec<&str>> = segments
        .iter()
        .map(|s| {
            s.children
                .iter()
                .map(|o| o.label.split(' ').next().unwrap())
                .collect()
        })
        .collect();
    let bar = ["GSPCOL", "GBAR", "GBOX", "GEAR"];
    let mut first = vec!["BSI", "GSFLW", "GBOX"];
    for _ in 0..4 {
        first.extend(bar);
    }
    assert_eq!(
        orders,
        [
            first,
            vec!["BSI", "GSFLW", "GLINE"],
            vec!["BSI", "GSPCOL", "GSFLW", "GSAP", "GFARC"],
        ]
    );
    let gline = &segments[1].children[2];
    let points: Vec<_> = gline.children[2..]
        .iter()
        .map(|p| {
            format!(
                "{} {}",
                p.children[0].value_text(),
                p.children[1].value_text()
            )
        })
        .collect();
    assert_eq!(points, ["76 76", "1058 76"]);
}

#[test]
fn barcode_sample_decodes_bar_codes() {
    let file = sample("sample-barcode.afp");
    let data = file.bytes();
    let index = Index::build(data);
    assert!(index.anomalies.is_empty());
    let tree = &index.tree;
    // Two bar code objects, with their environment groups, in page 4.
    assert_eq!(tree.len(), NODES + 4);
    let objects: Vec<_> = (0..tree.len() as u32)
        .filter(|&id| acronym(tree, id) == "BBC")
        .collect();
    let names: Vec<_> = objects.iter().map(|&id| name(tree, id)).collect();
    assert_eq!(names, ["BCD00001", "BCD00002"]);
    let page = tree.ancestors(objects[0]).nth(1).unwrap();
    assert_eq!(tree.page_number(page), Some(4));

    let decoded = decode_all(data, &index);
    for d in &decoded {
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let unparsed = d
            .flatten()
            .into_iter()
            .any(|(_, p)| p.role == Role::Unparsed);
        assert!(!unparsed, "{}", d.def.unwrap().acronym);
    }
    let bdds: Vec<_> = find(&decoded, "BDD").collect();
    assert!(values(bdds[0], 2).contains(&"Modifier=X'02'".to_owned()));
    let triplet = &bdds[1].parts.last().unwrap().children[1];
    assert_eq!(triplet.label, "X'4E' Color Specification");

    // The Code 128 symbol has no special functions; the QR Code has some.
    let structure = |d: &Decoded| -> Vec<String> {
        d.parts.last().unwrap().children[0]
            .children
            .iter()
            .map(|p| format!("{} {}", p.label, p.value_text()))
            .collect()
    };
    let bdas: Vec<_> = find(&decoded, "BDA").collect();
    assert_eq!(
        structure(bdas[0]),
        [
            "Bar code flags X'20' HRI below",
            "X offset 32",
            "Y offset 64",
            "Data 10 bytes"
        ]
    );
    let qr = structure(bdas[1]);
    assert_eq!(qr[3], "QR Code Special-Function Parameters ");
    assert_eq!(qr[4], "Data 21 bytes");
}

#[test]
fn font_sample_decodes_font_resources() {
    let file = sample("sample-font.afp");
    let data = file.bytes();
    let index = Index::build(data);
    assert!(index.anomalies.is_empty());
    let tree = &index.tree;
    // Three resources, each a BRS holding its Begin.
    assert_eq!(tree.len(), NODES + 6);
    let fonts: Vec<_> = (0..tree.len() as u32)
        .filter(|&id| ["BCP", "BFN", "BCF"].contains(&acronym(tree, id)))
        .map(|id| (acronym(tree, id), name(tree, id)))
        .collect();
    assert_eq!(
        fonts,
        [
            ("BCP", "T1SAMPLE".into()),
            ("BFN", "C0SAMPLE".into()),
            ("BCF", "X0SAMPLE".into())
        ]
    );

    let decoded = decode_all(data, &index);
    for d in &decoded {
        assert!(d.anomalies.is_empty(), "{:?}", d.anomalies);
        let unparsed = d
            .flatten()
            .into_iter()
            .any(|(_, p)| p.role == Role::Unparsed);
        assert!(!unparsed, "{}", d.def.unwrap().acronym);
    }
    // Repeating groups sized by the control fields of CPC, FNC and CFC.
    let groups = |acronym: &str| -> Vec<Vec<String>> {
        let d = find(&decoded, acronym).next().unwrap();
        d.parts
            .iter()
            .filter(|p| p.role == Role::Group)
            .map(|g| {
                g.children
                    .iter()
                    .map(|c| format!("{}={}", c.label, c.value_text()))
                    .collect()
            })
            .collect()
    };
    let cpi = groups("CPI");
    assert_eq!(cpi.len(), 2);
    assert_eq!(cpi[0][0], "GCGID=\"LA020000\"");
    assert_eq!(cpi[0][2], "CodePoint=193");
    let fni = groups("FNI");
    assert_eq!(fni.len(), 2);
    assert_eq!(fni[1][5], "FNMCnt=1");
    assert_eq!(groups("FNM")[1][2], "PatDOset=8");
    assert_eq!(groups("FNO")[0][1], "CharRot=X'0000' 0 degrees");
    assert_eq!(groups("FNP")[0][10], "UscorePos=-2");
    assert_eq!(groups("CFI")[0][1], "CPName=\"T1SAMPLE\"");
    let bcp = find(&decoded, "BCP").next().unwrap();
    assert_eq!(
        bcp.parts.last().unwrap().label,
        "X'62' Local Date and Time Stamp"
    );
}

#[test]
fn form_map_sample_decodes() {
    let file = sample("sample-formmap.afp");
    let data = file.bytes();
    let index = Index::build(data);
    assert!(index.anomalies.is_empty(), "{:?}", index.anomalies);
    let tree = &index.tree;
    // The print file holds the rest: its form map, medium maps and overlay too.
    assert!(index.records.iter().enumerate().all(|(i, _)| {
        let node = tree.node_of(i as u32).unwrap();
        acronym(tree, tree.ancestors(node).last().unwrap()) == "BPF"
    }));
    let names = |wanted: &str| -> Vec<String> {
        let nodes = (0..tree.len() as u32).filter(|&id| acronym(tree, id) == wanted);
        nodes.map(|id| name(tree, id)).collect()
    };
    assert_eq!(names("BFM"), ["F1SAMPLE"]);
    // Those the document invokes and includes.
    assert_eq!(names("BMM"), ["M1LETTER", "M1INVOIC"]);
    assert_eq!(names("BMO"), ["O1SAMPLE"]);

    let decoded = decode_all(data, &index);
    for d in &decoded {
        let acronym = d.def.unwrap().acronym;
        assert!(d.anomalies.is_empty(), "{acronym}: {:?}", d.anomalies);
        let unparsed = d.flatten().into_iter();
        let unparsed = unparsed.filter(|(_, p)| p.role == Role::Unparsed).count();
        assert_eq!(unparsed, 0, "{acronym}");
    }
    // Sides of the pages, one by one.
    let sides: Vec<_> = find(&decoded, "PGP")
        .flat_map(|d| d.leaves())
        .filter(|p| p.label == "SHside")
        .map(|p| p.value_text())
        .collect();
    assert_eq!(sides.len(), 5);
    assert_eq!(sides[4], "X'20' N-up partition 2, front side");
}

#[test]
fn page_definition_sample_decodes() {
    let file = sample("sample-pagedef.afp");
    let data = file.bytes();
    let index = Index::build(data);
    assert!(index.anomalies.is_empty(), "{:?}", index.anomalies);
    let decoded = decode_all(data, &index);
    for d in &decoded {
        let acronym = d.def.unwrap().acronym;
        assert!(d.anomalies.is_empty(), "{acronym}: {:?}", d.anomalies);
        let parts = d.flatten();
        let unparsed = parts.iter().filter(|(_, p)| p.role == Role::Unparsed);
        assert_eq!(unparsed.count(), 0, "{acronym}");
    }
    let content = |acronym: &str| -> Vec<String> {
        let id = registry::sf_by_acronym(acronym).unwrap().id;
        let records = index.records.iter().enumerate().filter(|(_, r)| r.id == id);
        records
            .map(|(i, _)| describe(data, &index.records, i, CodePage::Cp500, 80).unwrap())
            .collect()
    };
    assert_eq!(content("BDM"), ["LINES", "RECORDS", "XML"]);
    assert_eq!(content("LND"), ["at 720, 720", "S1SAMPLE at 720, 960"]);
    assert_eq!(
        content("RCD"),
        ["HEADER at 720, 720", "DETAIL at 720, -240"]
    );
    assert_eq!(content("XMD"), ["customer at 720, 720", "name at 720, 960"]);
    assert_eq!(content("FDX"), ["CONFIDENTIAL"]);
    assert_eq!(content("CCP"), ["M1INVOIC, RECORDS TOTAL"]);
    // The tests of the CCP, as long as its RGLgth.
    let ccp = find(&decoded, "CCP").next().unwrap();
    let comparisons: Vec<_> = ccp
        .leaves()
        .into_iter()
        .filter(|p| p.label == "Comparison")
        .collect();
    let comparisons: Vec<_> = comparisons.iter().map(|p| p.value_text()).collect();
    assert_eq!(comparisons, ["X'00' Any change", "X'01' Equal to"]);
}

#[test]
fn index_sample_points_at_its_pages() {
    let file = sample("sample-index.afp");
    let data = file.bytes();
    let index = Index::build(data);
    assert!(index.anomalies.is_empty(), "{:?}", index.anomalies);
    let decoded = decode_all(data, &index);
    for d in &decoded {
        let acronym = d.def.unwrap().acronym;
        assert!(d.anomalies.is_empty(), "{acronym}: {:?}", d.anomalies);
        let parts = d.flatten();
        let unparsed = parts.iter().filter(|(_, p)| p.role == Role::Unparsed);
        assert_eq!(unparsed.count(), 0, "{acronym}");
    }

    // Each index element gives where a page group or page begins and its extent.
    let number = |d: &Decoded, label: &str| -> u64 {
        let leaf = d.leaves().into_iter().find(|p| p.label == label);
        leaf.unwrap().value_text().parse().unwrap()
    };
    let tree = &index.tree;
    let begin = |id: u32| index.records[tree.node(id).begin as usize].offset;
    let end = |id: u32| index.records[tree.node(id).last.unwrap() as usize].end();
    let nodes = |wanted: &[&str]| -> Vec<u32> {
        let ids = 0..tree.len() as u32;
        ids.filter(|&id| wanted.contains(&acronym(tree, id)))
            .collect()
    };
    let document = nodes(&["BDT"])[0];
    let targets = nodes(&["BNG", "BPG"]);
    let elements: Vec<_> = find(&decoded, "IEL").collect();
    assert_eq!(elements.len(), targets.len());
    for (d, &node) in elements.iter().zip(&targets) {
        assert_eq!(number(d, "DirByOff"), begin(node) - begin(document));
        assert_eq!(number(d, "ByteExt"), end(node) - begin(node));
        let record = tree.node(node).begin - tree.node(document).begin;
        assert_eq!(number(d, "SFOff"), u64::from(record));
    }
}

/// The first node with this acronym and name.
fn node(tree: &Tree, wanted: &str, named: &str) -> u32 {
    let mut ids = 0..tree.len() as u32;
    ids.find(|&id| acronym(tree, id) == wanted && name(tree, id) == named)
        .unwrap()
}

fn extract(data: &[u8], index: &Index, node: u32, format: Format) -> Vec<u8> {
    let mut extraction = Extraction::new(index, node, format, CodePage::Cp500).unwrap();
    assert!(!extraction.missing_end);
    let mut out = Vec::new();
    while !extraction
        .advance(data, index, 10_000, &mut out)
        .unwrap()
        .is_complete()
    {}
    out
}

#[test]
fn pages_extract_as_documents() {
    for sample_name in ["sample.afp", "sample-rdw.afp", "sample-index.afp"] {
        let file = sample(sample_name);
        let data = file.bytes();
        let index = Index::build(data);
        for &page in index.tree.pages() {
            let out = extract(data, &index, page, Format::Document);
            // A clean file in the same envelope, holding the resources and this page.
            assert_eq!(envelope::detect(&out), envelope::detect(data));
            let copy = Index::build(&out);
            assert!(copy.anomalies.is_empty(), "{:?}", copy.anomalies);
            assert_eq!(page_names(&copy.tree), [name(&index.tree, page)]);
            assert_eq!(count(&copy, "BRG"), 1);
            assert_eq!(count(&copy, "BDI"), 0);
            assert_eq!(count(&copy, "IMM"), 1);
            let bytes = |index: &Index, data: &[u8], node: u32| {
                let n = index.tree.node(node);
                let start = index.records[n.begin as usize].offset as usize;
                let end = index.records[n.last.unwrap() as usize].end() as usize;
                data[start..end].to_vec()
            };
            let copied = copy.tree.pages()[0];
            assert_eq!(bytes(&copy, &out, copied), bytes(&index, data, page));
        }
    }
}

#[test]
fn resources_and_contents_extract() {
    let file = sample("sample-formmap.afp");
    let data = file.bytes();
    let index = Index::build(data);
    let tree = &index.tree;
    let form_map = node(tree, "BRS", "F1SAMPLE");
    assert_eq!(
        Format::of(&index, form_map),
        [Format::Resource, Format::Records]
    );
    let out = extract(data, &index, form_map, Format::Resource);
    let copy = Index::build(&out);
    assert!(copy.anomalies.is_empty());
    let ends = [copy.records[0], *copy.records.last().unwrap()];
    let ends = ends.map(|r| registry::sf(r.id).unwrap().acronym);
    assert_eq!(ends, ["BFM", "EFM"]);

    // The embedded font, whole: as long as its table directory says.
    let font = node(tree, "BRS", "RES00002");
    assert_eq!(Format::of(&index, font)[0], Format::Content);
    assert_eq!(Format::Content.extension(data, &index, font), "ttf");
    let ttf = extract(data, &index, font, Format::Content);
    let u32_at = |at: usize| u32::from_be_bytes(ttf[at..at + 4].try_into().unwrap()) as usize;
    let tables = usize::from(u16::from_be_bytes([ttf[4], ttf[5]]));
    let end = (0..tables).map(|t| u32_at(12 + 16 * t + 8) + u32_at(12 + 16 * t + 12));
    let end = end.max().unwrap();
    assert!((end..end + 4).contains(&ttf.len()), "{end} {}", ttf.len());

    // A BRS without a container has no content.
    let overlay = node(tree, "BRS", "O1SAMPLE");
    assert!(!Format::of(&index, overlay).contains(&Format::Content));
}

#[test]
fn text_extracts_by_page() {
    let file = sample("sample.afp");
    let data = file.bytes();
    let index = Index::build(data);
    let text = |node| String::from_utf8(extract(data, &index, node, Format::Text)).unwrap();
    let pages = index.tree.pages();
    let first = text(pages[0]);
    assert!(
        first.contains("Jane Doe\n12 Example Street\n75000 Paris\n"),
        "{first}"
    );
    // UTF-16BE, letter by letter.
    assert!(text(pages[3]).contains("Embedded TrueType font: DejaVu Sans — àéîõü €\n"));
    // Pages follow each other, a blank line between them.
    let document = text(node(&index.tree, "BDT", "DOC00001"));
    let expected: Vec<_> = pages.iter().map(|&p| text(p)).collect();
    assert_eq!(document, expected.join("\n"));
}

#[test]
fn every_text_of_the_sample_can_be_replaced() {
    let encoding = TextEncoding::Ebcdic(CodePage::Cp500);
    for sample_name in ["sample.afp", "sample-rdw.afp"] {
        let file = sample(sample_name);
        let data = file.bytes();
        let index = Index::build(data);
        let mut edits = Edits::default();
        let mut expected = Vec::new();
        for rec in 0..index.records.len() as u32 {
            let Ok(fragments) = edits.fragments(data, &index, rec, encoding) else {
                continue;
            };
            // One character more in each, the last first as one may become several.
            for (n, f) in fragments.iter().enumerate().rev() {
                assert_eq!(f.limit, None, "{}", f.text);
                let text = format!("{}x", f.text);
                assert_eq!(
                    edits.set_text(data, &index, rec, n, &text, encoding),
                    Ok(true)
                );
            }
            expected.push(
                fragments
                    .iter()
                    .map(|f| format!("{}x", f.text))
                    .collect::<Vec<_>>(),
            );
        }
        let mut save = edits.save(data, &index);
        let mut out = Vec::new();
        while !save.advance(data, 50_000, &mut out).unwrap().is_complete() {}
        let copy = Index::build(&out);
        assert!(copy.anomalies.is_empty(), "{:?}", copy.anomalies);
        assert_eq!(copy.records.len(), index.records.len());
        assert!(
            decode_all(&out, &copy)
                .iter()
                .all(|d| d.anomalies.is_empty())
        );
        let none = Edits::default();
        let texts: Vec<Vec<String>> = (0..copy.records.len() as u32)
            .filter_map(|r| none.fragments(&out, &copy, r, encoding).ok())
            .map(|f| f.into_iter().map(|f| f.text).collect())
            .collect();
        assert_eq!(texts, expected);
    }
}

#[test]
fn deleting_warns_about_references_and_the_index() {
    let file = sample("sample-formmap.afp");
    let data = file.bytes();
    let index = Index::build(data);
    let mut edits = Edits::default();
    let begin = |index: &Index, acronym: &str, name: &str| {
        index.tree.node(node(&index.tree, acronym, name)).begin
    };
    let overlay = edits
        .deletion(&index, begin(&index, "BRS", "O1SAMPLE"))
        .unwrap();
    let by = edits.reference_to(data, &index, &overlay).unwrap();
    assert_eq!(
        registry::sf(index.records[by as usize].id).unwrap().acronym,
        "MMO"
    );
    // Medium maps are named by IMMs.
    let medium_map = edits
        .deletion(&index, begin(&index, "BMM", "M1INVOIC"))
        .unwrap();
    let by = edits.reference_to(data, &index, &medium_map).unwrap();
    assert_eq!(
        registry::sf(index.records[by as usize].id).unwrap().acronym,
        "IMM"
    );
    let page = edits
        .deletion(&index, begin(&index, "BPG", "PGN00002"))
        .unwrap();
    assert_eq!(edits.reference_to(data, &index, &page), None);
    edits.delete(page);
    assert!(!edits.breaks_index(&index), "no index in this file");

    let file = sample("sample-index.afp");
    let index = Index::build(file.bytes());
    let mut edits = Edits::default();
    let page = edits
        .deletion(&index, begin(&index, "BPG", "PGN00002"))
        .unwrap();
    edits.delete(page);
    assert!(edits.breaks_index(&index));
    let document_index = edits
        .deletion(&index, begin(&index, "BDI", "INDEX001"))
        .unwrap();
    edits.delete(document_index);
    assert!(!edits.breaks_index(&index));
}

/// A record changed decodes as in its file: with the rest of its object.
#[test]
fn records_decode_the_same_in_their_context() {
    for sample_name in ["sample-barcode.afp", "sample-font.afp"] {
        let file = sample(sample_name);
        let data = file.bytes();
        let index = Index::build(data);
        let edits = Edits::default();
        for rec in 0..index.records.len() {
            let edited = edits.record(data, &index, rec as u32).unwrap();
            let (bytes, records, at) = edits.in_context(data, &index, rec as u32, &edited);
            let labels = |d: &Decoded| -> Vec<String> {
                let parts = d.flatten().into_iter();
                parts
                    .map(|(_, p)| format!("{} {}", p.label, p.value_text()))
                    .collect()
            };
            let there = decode_in(&bytes, &records, at, CodePage::Cp500);
            let here = decode_in(data, &index.records, rec, CodePage::Cp500);
            assert_eq!(labels(&there), labels(&here));
            assert!(there.anomalies.is_empty());
        }
    }
}

/// Every field with a typed value changes to another, on its own, and reads back;
/// texts may grow, with the lengths of what holds them.
#[test]
fn every_field_of_the_samples_can_change() {
    let cp = CodePage::Cp500;
    let mut changed = std::collections::BTreeMap::new();
    for sample_name in [
        "sample.afp",
        "sample-rdw.afp",
        "sample-barcode.afp",
        "sample-formmap.afp",
        "sample-index.afp",
        "sample-pagedef.afp",
    ] {
        let file = sample(sample_name);
        let data = file.bytes();
        let index = Index::build(data);
        let mut seen = std::collections::BTreeSet::new();
        for rec in 0..index.records.len() {
            let parts = decode_in(data, &index.records, rec, cp).flatten().len();
            // Once per type and size is enough.
            if !seen.insert((index.records[rec].id, parts)) {
                continue;
            }
            for n in 0..parts.min(60) {
                let mut edits = Edits::default();
                let Ok(field) = edits.field(data, &index, rec as u32, n, cp) else {
                    continue;
                };
                let value = match (&field.value, &field.kind) {
                    (FieldValue::Text(t), FieldKind::Text { fixed: true, .. }) => {
                        FieldValue::Text(if t == "Z" { "Y" } else { "Z" }.to_owned())
                    }
                    (FieldValue::Text(t), _) => FieldValue::Text(format!("{t}Z")),
                    (FieldValue::Number(v), FieldKind::Number { max, .. }) => {
                        FieldValue::Number(if v == max { v - 1 } else { v + 1 })
                    }
                    (FieldValue::Raw(raw), _) => FieldValue::Raw(raw ^ 1),
                    _ => unreachable!(),
                };
                let name = field.def.name;
                let result = edits.set_field(data, &index, rec as u32, n, &value, cp);
                if matches!(name, "AltText" | "SegData") || result == Err(EditError::FixedSize) {
                    continue;
                }
                assert_eq!(result, Ok(true), "{sample_name} {rec} {n} {name}");
                let now = edits.field(data, &index, rec as u32, n, cp).unwrap();
                assert_eq!(now.value, value, "{name}");
                *changed.entry(name).or_insert(0) += 1;
                if matches!(value, FieldValue::Text(_)) {
                    let edited = edits.edited(rec as u32).unwrap();
                    let (bytes, records, at) = edits.in_context(data, &index, rec as u32, edited);
                    let d = decode_in(&bytes, &records, at, cp);
                    assert!(d.anomalies.is_empty(), "{name}: {:?}", d.anomalies);
                }
            }
        }
    }
    for name in [
        "AttVal", "FQName", "XoaOset", "MFCScpe", "PgFlgs", "DocName", "TRNDATA",
    ] {
        assert!(changed.contains_key(name), "{name} {changed:?}");
    }
}
