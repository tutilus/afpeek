//! Reading, indexing and decoding of AFP (MO:DCA) files, independent of any UI.

pub mod anomaly;
pub mod file;
pub mod index;
pub mod introducer;
pub mod registry;

#[cfg(test)]
mod testutil;

pub use anomaly::{Anomaly, AnomalyKind};
pub use file::AfpFile;
pub use index::{Index, Record};
pub use introducer::{Introducer, SfId, SfLayout};
