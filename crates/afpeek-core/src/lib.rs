//! Reading, indexing and decoding of AFP (MO:DCA) files, independent of any UI.

pub mod anomaly;
pub mod decode;
pub mod describe;
pub mod ebcdic;
pub mod edit;
pub mod envelope;
pub mod extract;
pub mod file;
pub mod index;
pub mod introducer;
pub mod raw;
pub mod registry;
pub mod search;
pub mod summary;
mod text;
pub mod tree;

#[cfg(test)]
mod testutil;

pub use anomaly::{Anomaly, AnomalyKind};
pub use decode::{Decoded, Part, PartDef, Role, Value, decode, decode_in};
pub use describe::describe;
pub use ebcdic::CodePage;
pub use edit::{EditError, Edits};
pub use envelope::Envelope;
pub use extract::{Extraction, Format};
pub use file::AfpFile;
pub use index::{Index, IndexBuilder, Progress, Record};
pub use introducer::{Introducer, SfId, SfLayout};
pub use raw::RawEdits;
pub use search::{
    Case, Context, Hit, MatchCounts, Query, QueryError, SearchOptions, Searcher, TextEncoding,
};
pub use summary::{Counts, Summary};
pub use tree::{Node, NodeId, RecIdx, Tree};
