//! Indexes a file and prints timing and counts:
//! `cargo run --release -p afpeek-core --example index -- file.afp`

use std::time::Instant;

use afpeek_core::{AfpFile, Counts, Index, SfId, envelope, registry};

fn main() -> std::io::Result<()> {
    let path = std::env::args().nth(1).expect("usage: index <file.afp>");
    let file = AfpFile::open(&path)?;
    let data = file.bytes();

    let start = Instant::now();
    let envelope = envelope::detect(data);
    let index = Index::build_with(data, envelope);
    let elapsed = start.elapsed();

    let mib = data.len() as f64 / (1 << 20) as f64;
    println!("envelope:  {}", envelope.name());
    println!("size:      {mib:.1} MiB");
    println!("records:   {}", index.records.len());
    println!("anomalies: {}", index.anomalies.len());
    println!(
        "nodes:     {} ({} pages)",
        index.tree.len(),
        index.tree.pages().len()
    );
    let summary = &index.summary;
    println!("resources: {}", list(&summary.resources));
    println!("objects:   {}", list(&summary.objects()));
    println!("references: {}", list(&summary.references()));
    println!(
        "time:      {elapsed:.2?} ({:.0} MiB/s)",
        mib / elapsed.as_secs_f64()
    );
    Ok(())
}

/// `BPS 1, BOC 1`: acronyms and counts.
fn list(counts: &Counts<SfId>) -> String {
    counts
        .iter()
        .map(|(id, n)| format!("{} {n}", registry::sf(id).map_or("?", |d| d.acronym)))
        .collect::<Vec<_>>()
        .join(", ")
}
