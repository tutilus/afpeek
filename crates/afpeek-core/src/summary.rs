//! What a file holds, counted during the indexing pass: shared by the frontends.

use crate::anomaly::{Anomaly, AnomalyKind};
use crate::introducer::SfId;

const BEGIN_DOCUMENT: SfId = SfId([0xD3, 0xA8, 0xA8]);
const BEGIN_PAGE_GROUP: SfId = SfId([0xD3, 0xA8, 0xAD]);
const BEGIN_PAGE: SfId = SfId([0xD3, 0xA8, 0xAF]);
pub(crate) const BEGIN_RESOURCE_GROUP: SfId = SfId([0xD3, 0xA8, 0xC6]);
pub(crate) const BEGIN_RESOURCE: SfId = SfId([0xD3, 0xA8, 0xCE]);

/// Begins of data objects (MO:DCA ch. 4, p. 105): bar code, graphics, image,
/// object container, presentation text, and IM image (appendix C, p. 629).
const OBJECTS: &[SfId] = &[
    SfId([0xD3, 0xA8, 0x7B]), // BII
    SfId([0xD3, 0xA8, 0x92]), // BOC
    SfId([0xD3, 0xA8, 0x9B]), // BPT
    SfId([0xD3, 0xA8, 0xBB]), // BGR
    SfId([0xD3, 0xA8, 0xEB]), // BBC
    SfId([0xD3, 0xA8, 0xFB]), // BIM
];

/// Map and Include fields, which reference resources by name (MO:DCA ch. 4,
/// "Resource Object Mapping", p. 14, and ch. 5).
pub(crate) const REFERENCES: &[SfId] = &[
    SfId([0xD3, 0xAB, 0x8A]), // MCF
    SfId([0xD3, 0xAB, 0xAF]), // MPG
    SfId([0xD3, 0xAB, 0xC3]), // MDR
    SfId([0xD3, 0xAB, 0xD8]), // MPO
    SfId([0xD3, 0xAF, 0x5F]), // IPS
    SfId([0xD3, 0xAF, 0xAF]), // IPG
    SfId([0xD3, 0xAF, 0xC3]), // IOB
    SfId([0xD3, 0xAF, 0xD8]), // IPO
    SfId([0xD3, 0xB1, 0x5F]), // MPS
    SfId([0xD3, 0xB1, 0x8A]), // MCF-1
    SfId([0xD3, 0xB1, 0xDF]), // MMO
];

/// Records by ID, counted by [`IndexBuilder`](crate::IndexBuilder) with an
/// increment per record, then moved into a [`Summary`].
#[derive(Debug)]
pub(crate) struct RecordCounts {
    /// Class D3 IDs (all MO:DCA, FOCA and line data fields) by type and category.
    dense: Vec<u32>,
    /// Keys of `dense` counted since the last flush.
    touched: Vec<u16>,
    /// Line data and other classes.
    other: Counts<SfId>,
}

impl Default for RecordCounts {
    fn default() -> Self {
        Self {
            dense: vec![0; 1 << 16],
            touched: Vec::new(),
            other: Counts::default(),
        }
    }
}

impl RecordCounts {
    pub fn add(&mut self, id: SfId) {
        if id.class_code() != 0xD3 {
            self.other.add(id, 1);
            return;
        }
        let key = u16::from_be_bytes([id.type_code(), id.category_code()]);
        let n = &mut self.dense[usize::from(key)];
        if *n == 0 {
            self.touched.push(key);
        }
        *n += 1;
    }

    /// Moves the counts into `summary`.
    pub fn flush(&mut self, summary: &mut Summary) {
        for key in self.touched.drain(..) {
            let [ty, category] = key.to_be_bytes();
            let n = std::mem::take(&mut self.dense[usize::from(key)]);
            summary
                .records
                .add(SfId([0xD3, ty, category]), u64::from(n));
        }
        summary.records.merge(&std::mem::take(&mut self.other));
    }
}

/// Occurrences by key, sorted by key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counts<K>(Vec<(K, u64)>);

impl<K> Default for Counts<K> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: Ord + Copy> Counts<K> {
    pub fn add(&mut self, key: K, n: u64) {
        // Records of one kind often follow each other (PTX, IPD…).
        if let Some(last) = self.0.last_mut()
            && last.0 == key
        {
            last.1 += n;
            return;
        }
        match self.0.binary_search_by(|(k, _)| k.cmp(&key)) {
            Ok(i) => self.0[i].1 += n,
            Err(i) => self.0.insert(i, (key, n)),
        }
    }

    pub fn get(&self, key: K) -> u64 {
        self.0
            .binary_search_by(|(k, _)| k.cmp(&key))
            .map_or(0, |i| self.0[i].1)
    }

    pub fn iter(&self) -> impl Iterator<Item = (K, u64)> + '_ {
        self.0.iter().copied()
    }

    pub fn total(&self) -> u64 {
        self.0.iter().map(|&(_, n)| n).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn merge(&mut self, other: &Counts<K>) {
        for (k, n) in other.iter() {
            self.add(k, n);
        }
    }

    /// Only the keys in `keys`.
    fn only(&self, keys: &[K]) -> Counts<K> {
        Counts(
            self.0
                .iter()
                .copied()
                .filter(|(k, _)| keys.contains(k))
                .collect(),
        )
    }
}

/// Counts over what is indexed so far; chunks add up with [`Summary::merge`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// Records by ID, line data included.
    pub records: Counts<SfId>,
    /// Inline resources by the ID of their Begin: directly inside a Begin
    /// Resource, or a resource group without one (MO:DCA p. 94–95).
    pub resources: Counts<SfId>,
    /// Index anomalies by [`AnomalyKind::name`]; decoding finds others.
    pub anomalies: Counts<&'static str>,
}

impl Summary {
    pub fn documents(&self) -> u64 {
        self.records.get(BEGIN_DOCUMENT)
    }

    pub fn page_groups(&self) -> u64 {
        self.records.get(BEGIN_PAGE_GROUP)
    }

    pub fn pages(&self) -> u64 {
        self.records.get(BEGIN_PAGE)
    }

    /// Data objects by the ID of their Begin, inline resources included.
    pub fn objects(&self) -> Counts<SfId> {
        self.records.only(OBJECTS)
    }

    /// Map and Include fields by ID: resources used, inline or not.
    pub fn references(&self) -> Counts<SfId> {
        self.records.only(REFERENCES)
    }

    pub fn merge(&mut self, other: &Summary) {
        self.records.merge(&other.records);
        self.resources.merge(&other.resources);
        self.anomalies.merge(&other.anomalies);
    }

    pub(crate) fn anomalies(&mut self, anomalies: &[Anomaly]) {
        for a in anomalies {
            self.anomalies.add(a.kind.name(), 1);
        }
    }

    /// A Begin `id` opened inside `parent`.
    pub(crate) fn begin(&mut self, id: SfId, parent: Option<SfId>) {
        let inline = match parent {
            Some(BEGIN_RESOURCE) => true,
            Some(BEGIN_RESOURCE_GROUP) => id != BEGIN_RESOURCE,
            _ => false,
        };
        if inline {
            self.resources.add(id, 1);
        }
    }
}

impl AnomalyKind {
    /// Short name of the kind, without its values.
    pub fn name(&self) -> &'static str {
        match self {
            AnomalyKind::Unrecognized { .. } => "unrecognized bytes",
            AnomalyKind::BadLength { .. } => "invalid length",
            AnomalyKind::BadExtension { .. } => "invalid extension",
            AnomalyKind::BadPadding { .. } => "invalid padding",
            AnomalyKind::MissingEnd { .. } => "missing End",
            AnomalyKind::UnmatchedEnd { .. } => "End without Begin",
            AnomalyKind::BadTriplet { .. } => "invalid triplet",
            AnomalyKind::BadGroup { .. } => "invalid repeating group",
            AnomalyKind::ShortField { .. } => "field missing or short",
            AnomalyKind::BadSequence { .. } => "invalid sequence length",
            AnomalyKind::UnknownSequence { .. } => "unknown sequence",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;
    use crate::registry;
    use crate::testutil::{BDT, BNG, BPG, BPT, EDT, ENG, EPG, EPT, SfBuilder, ebcdic};

    const BRG: [u8; 3] = [0xD3, 0xA8, 0xC6];
    const ERG: [u8; 3] = [0xD3, 0xA9, 0xC6];
    const BRS: [u8; 3] = [0xD3, 0xA8, 0xCE];
    const ERS: [u8; 3] = [0xD3, 0xA9, 0xCE];
    const BPS: [u8; 3] = [0xD3, 0xA8, 0x5F];
    const EPS: [u8; 3] = [0xD3, 0xA9, 0x5F];
    const IPS: [u8; 3] = [0xD3, 0xAF, 0x5F];

    fn file(fields: &[[u8; 3]]) -> Vec<u8> {
        let name = ebcdic("NAME0001");
        fields
            .iter()
            .flat_map(|&id| SfBuilder::new(id).data(&name).build())
            .collect()
    }

    #[test]
    fn tables_name_registered_fields() {
        for &id in OBJECTS.iter().chain(REFERENCES) {
            assert!(registry::sf(id).is_some(), "{id}");
        }
        assert!(OBJECTS.is_sorted() && REFERENCES.is_sorted());
        let acronym = |id| registry::sf(id).map(|d| d.acronym);
        assert_eq!(acronym(BEGIN_RESOURCE), Some("BRS"));
        assert_eq!(acronym(BEGIN_RESOURCE_GROUP), Some("BRG"));
    }

    #[test]
    fn counts_components_resources_and_anomalies() {
        let data = file(&[
            BRG, BRS, BPS, EPS, ERS, // wrapped in a BRS
            BPS, EPS, // directly in the group
            ERG, BDT, BNG, BPG, IPS, BPT, EPT, EPG, BPG, BPT, EPT, ENG, EDT, EPG,
        ]);
        let summary = Index::build(&data).summary;
        assert_eq!(summary.documents(), 1);
        assert_eq!(summary.page_groups(), 1);
        assert_eq!(summary.pages(), 2);
        assert_eq!(summary.records.total(), 21);
        let bps = SfId(BPS);
        assert_eq!(summary.resources.iter().collect::<Vec<_>>(), [(bps, 2)]);
        assert_eq!(
            summary.objects().iter().collect::<Vec<_>>(),
            [(SfId(BPT), 2)]
        );
        assert_eq!(
            summary.references().iter().collect::<Vec<_>>(),
            [(SfId(IPS), 1)]
        );
        // The second page lacks its End, and the last EPG has no Begin.
        let anomalies: Vec<_> = summary.anomalies.iter().collect();
        assert_eq!(anomalies, [("End without Begin", 1), ("missing End", 1)]);
    }

    #[test]
    fn chunks_add_up_to_the_whole() {
        let data = file(&[BRG, BRS, BPS, EPS, ERS, ERG, BDT, BPG, BPT, EPT, EPG, EDT]);
        let whole = Index::build(&data).summary;
        let envelope = crate::envelope::detect(&data);
        let mut builder = crate::IndexBuilder::new(&data, envelope);
        let mut index = Index::default();
        while !builder.progress().is_complete() {
            let mut chunk = Index::default();
            builder.advance(1, &mut chunk);
            index.append(chunk);
        }
        assert_eq!(index.summary, whole);
    }
}
