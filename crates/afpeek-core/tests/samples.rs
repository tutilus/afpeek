//! Checks the samples in `tests/data/samples` (see its README).

use std::path::PathBuf;

use afpeek_core::{
    AfpFile, AnomalyKind, Envelope, Index, SfId, SfLayout, envelope,
    registry::{self, SfType},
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
            // 5. Truncated EDT: bad length, then its remaining bytes.
            AnomalyKind::BadLength { length: 16 },
            AnomalyKind::Unrecognized { skipped: 9 },
        ]
    );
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
