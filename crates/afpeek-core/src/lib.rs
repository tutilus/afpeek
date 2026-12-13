//! Reading, indexing and decoding of AFP (MO:DCA) files, independent of any UI.

pub mod file;
pub mod index;
pub mod introducer;
pub mod registry;

pub use file::AfpFile;
pub use index::{Anomaly, Index, SfEntry};
pub use introducer::{Introducer, SfId};
